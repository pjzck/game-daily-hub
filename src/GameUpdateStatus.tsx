import { invoke } from "@tauri-apps/api/core";
import { ExternalLink, RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
import { errorMessage } from "./model";

interface GameUpdate {
  installedVersion: string | null;
  availableUpdate: string | null;
  preDownload: string | null;
  issue: string | null;
}

export function GameUpdateStatus({ tool, name, revision, disabled, onSettled }: {
  tool: "genshin" | "starrail";
  name: string;
  revision: number;
  disabled: boolean;
  onSettled?: (tool: "genshin" | "starrail", revision: number) => void;
}) {
  const [status, setStatus] = useState<GameUpdate | null>(null);
  const [checking, setChecking] = useState(true);
  const [opening, setOpening] = useState(false);
  const [openError, setOpenError] = useState("");

  useEffect(() => {
    let active = true;
    setChecking(true);
    setOpenError("");
    void invoke<GameUpdate>("check_game_update", { tool }).then(
      result => { if (active) setStatus(result); },
      reason => {
        if (active) setStatus({
          installedVersion: null, availableUpdate: null, preDownload: null, issue: errorMessage(reason),
        });
      },
    ).finally(() => {
      if (active) {
        setChecking(false);
        onSettled?.(tool, revision);
      }
    });
    return () => { active = false; };
  }, [tool, revision]);

  async function openLauncher() {
    setOpening(true);
    setOpenError("");
    try {
      await invoke("open_game_launcher", { tool });
    } catch (reason) {
      setOpenError(errorMessage(reason));
    } finally {
      setOpening(false);
    }
  }

  if (!status) {
    return checking ? <div className="game-update-row">
      <div className="game-update-details small muted">
        <RefreshCw size={12} className="spin" aria-hidden="true" />
        <span>正在检查本地版本与更新…</span>
      </div>
    </div> : null;
  }
  return <div className="game-update-row">
    <div aria-live="polite" className="game-update-details small">
      <span className="muted tabular">本地版本 {status.installedVersion ?? "未知"}</span>
      {checking ? <span className="muted">检查更新中…</span> : status.issue ? <span className="muted">{status.issue}</span> : <>
        <span className={status.availableUpdate ? "status-pill warning" : "muted"}>
          {status.availableUpdate ? "有更新 · " + status.availableUpdate : "无可用更新"}
        </span>
        <span className={status.preDownload ? "status-pill warning" : "muted"}>
          {status.preDownload ? "可预下载 · " + status.preDownload : "暂无预下载"}
        </span>
      </>}
    </div>
    {(status.availableUpdate || status.preDownload) &&
      <button type="button" className="button secondary slot-btn" aria-label={`打开 ${name} 的原启动器`}
        disabled={opening || disabled} onClick={() => void openLauncher()}>
        <ExternalLink size={13} aria-hidden="true" />{opening ? "正在打开…" : "打开原启动器"}
      </button>}
    {openError && <p className="small device-start-error" role="alert">{openError}</p>}
  </div>;
}
