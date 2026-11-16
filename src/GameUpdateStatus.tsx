import { invoke } from "@tauri-apps/api/core";
import { ExternalLink } from "lucide-react";
import { useEffect, useState } from "react";
import { errorMessage } from "./model";

interface GameUpdate {
  installedVersion: string | null;
  availableUpdate: string | null;
  preDownload: string | null;
  issue: string | null;
}

export function GameUpdateStatus({ tool, name, refreshing, disabled }: {
  tool: "genshin" | "starrail"; name: string; refreshing: boolean; disabled: boolean;
}) {
  const [update, setUpdate] = useState<GameUpdate | null>(null);
  const [opening, setOpening] = useState(false);
  const [openError, setOpenError] = useState("");

  useEffect(() => {
    if (refreshing) return;
    let active = true;
    setUpdate(null);
    setOpenError("");
    void invoke<GameUpdate>("check_game_update", { tool }).then(
      result => { if (active) setUpdate(result); },
      reason => {
        if (active) setUpdate({
          installedVersion: null, availableUpdate: null, preDownload: null, issue: errorMessage(reason),
        });
      },
    );
    return () => { active = false; };
  }, [tool, refreshing]);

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

  const status = refreshing ? null : update;
  return <div className="automation-tool-note game-update">
    <div aria-live="polite" className="game-update-details small">
      {status ? <>
        <span className="muted">本地版本 {status.installedVersion ?? "未知"}</span>
        {status.issue ? <span className="muted">{status.issue}</span> : <>
          <span className={status.availableUpdate ? "status-pill warning" : "muted"}>
            {status.availableUpdate ? "有更新 · " + status.availableUpdate : "无可用更新"}
          </span>
          <span className={status.preDownload ? "status-pill warning" : "muted"}>
            {status.preDownload ? "可预下载 · " + status.preDownload : "暂无预下载"}
          </span>
        </>}
      </> : <span className="muted">正在检测版本…</span>}
    </div>
    {(status?.availableUpdate || status?.preDownload) &&
      <button type="button" className="button secondary device-start" aria-label={`打开 ${name} 的原启动器`}
        disabled={opening || disabled} onClick={() => void openLauncher()}>
        <ExternalLink size={14} aria-hidden="true" />{opening ? "正在打开…" : "打开原启动器"}
      </button>}
    {openError && <p className="small device-start-error" role="alert">{openError}</p>}
  </div>;
}
