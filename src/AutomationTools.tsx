import { invoke } from "@tauri-apps/api/core";
import { Gamepad2, Play, RefreshCw } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { GameUpdateStatus } from "./GameUpdateStatus";
import { errorMessage, games } from "./model";

const tools = [
  { id: "genshin", name: games.genshin.name, subtitle: "PC 客户端" },
  { id: "starrail", name: games.starrail.name, subtitle: "PC 客户端" },
  { id: "maa", name: "MAA", subtitle: games.arknights.name },
  { id: "m9a", name: "M9A", subtitle: games.reverse1999.name },
] as const;

export type Tool = typeof tools[number]["id"] | "mumu";
type Action = "launch" | "choose" | "reset";
const commands: Record<Action, string> = {
  launch: "launch_automation_tool",
  choose: "choose_launch_path",
  reset: "reset_launch_path",
};
export interface ToolStatus {
  tool: Tool;
  status: "ready" | "running" | "missing";
  path: string | null;
  source: "auto" | "manual" | "environment";
}

export function useLaunchers(active: boolean) {
  const [rows, setRows] = useState<ToolStatus[]>([]);
  const [loading, setLoading] = useState(false);
  const [revision, setRevision] = useState(0);
  const [pending, setPending] = useState<Partial<Record<Tool, Action>>>({});
  const [issues, setIssues] = useState<Partial<Record<Tool, string>>>({});
  const [error, setError] = useState("");
  const reading = useRef<Promise<void> | null>(null);
  const genshinPath = pending.genshin ? null : rows.find(row => row.tool === "genshin")?.path;
  const starrailPath = pending.starrail ? null : rows.find(row => row.tool === "starrail")?.path;
  const maaPath = pending.maa ? null : rows.find(row => row.tool === "maa")?.path;
  const m9aPath = pending.m9a ? null : rows.find(row => row.tool === "m9a")?.path;

  useEffect(() => {
    if (!active || (!genshinPath && !starrailPath && !maaPath && !m9aPath)) return;
    const paths = {
      ...(genshinPath ? { genshin: genshinPath } : {}),
      ...(starrailPath ? { starrail: starrailPath } : {}),
      ...(maaPath ? { maa: maaPath } : {}),
      ...(m9aPath ? { m9a: m9aPath } : {}),
    };
    let checking = false;
    let stopped = false;
    async function checkProcesses() {
      if (checking || reading.current) return;
      checking = true;
      try {
        const result = await invoke<Pick<ToolStatus, "tool" | "path" | "status">[]>("check_launcher_processes", { paths });
        if (stopped || reading.current) return;
        setRows(current => {
          let changed = false;
          const next = current.map(row => {
            const process = result.find(entry => entry.tool === row.tool && entry.path === row.path);
            if (!process || process.status === row.status) return row;
            changed = true;
            return { ...row, status: process.status };
          });
          return changed ? next : current;
        });
      } catch {
        // Preserve the last status on a transient process query failure.
      } finally {
        checking = false;
      }
    }
    void checkProcesses();
    const timer = window.setInterval(checkProcesses, 1000);
    window.addEventListener("focus", checkProcesses);
    return () => {
      stopped = true;
      window.clearInterval(timer);
      window.removeEventListener("focus", checkProcesses);
    };
  }, [active, genshinPath, starrailPath, maaPath, m9aPath, revision]);

  async function refresh(showFeedback = false): Promise<boolean> {
    if (showFeedback) setLoading(true);
    let ok = true;
    if (!reading.current) {
      reading.current = invoke<ToolStatus[]>("list_automation_tools").then(result => {
        setRows(result);
        setIssues({});
        setError("");
        setRevision(current => current + 1);
      }, reason => {
        ok = false;
        setError(errorMessage(reason));
      }).finally(() => { reading.current = null; });
    }
    await reading.current;
    if (showFeedback) setLoading(false);
    return ok;
  }

  async function run(tool: Tool, action: Action) {
    setPending(current => ({ ...current, [tool]: action }));
    setIssues(current => ({ ...current, [tool]: undefined }));
    try {
      await reading.current;
      const result = await invoke<ToolStatus | null>(commands[action], { tool });
      if (!result) return false;
      setRows(current => [...current.filter(row => row.tool !== tool), result]);
      return true;
    } catch (reason) {
      setIssues(current => ({ ...current, [tool]: errorMessage(reason) }));
      return false;
    } finally {
      setPending(current => ({ ...current, [tool]: undefined }));
    }
  }

  return { rows, loading, revision, pending, issues, error, refresh, run };
}

export type Launchers = ReturnType<typeof useLaunchers>;

export function LauncherPath({ row }: { row?: ToolStatus }) {
  if (!row) return null;
  const source = row.source === "manual" ? "手动指定" : row.source === "environment" ? "环境变量" : "自动检测";
  return <div className="launcher-path-line">
    <span className="source-tag">{source}</span>
    <span className="small muted launcher-path" title={row.path ?? undefined}>
      {row.path ?? "未找到启动文件"}
    </span>
  </div>;
}

export function LauncherPathActions({ row, disabled, onChoose, onReset }: {
  row?: ToolStatus; disabled: boolean; onChoose: () => void; onReset: () => void;
}) {
  return <>
    <button type="button" className="button secondary device-start" disabled={disabled} onClick={onChoose}>
      {row?.source === "manual" ? "更换路径" : "手动添加"}
    </button>
    {row?.source === "manual" && <button type="button" className="button secondary device-start" disabled={disabled} onClick={onReset}>
      恢复自动
    </button>}
  </>;
}

export function AutomationTools({ data }: { data: Launchers }) {
  const { rows, loading, revision, pending, issues, error, refresh, run } = data;
  return <section className="panel automation-tools" aria-labelledby="automation-tools-title">
    <div className="panel-title">
      <h2 id="automation-tools-title">游戏与辅助工具</h2>
      <button type="button" className="button secondary device-start" onClick={() => void refresh(true)}
        disabled={loading || Object.values(pending).some(Boolean)}>
        <RefreshCw size={15} className={loading ? "spin" : undefined} />自动检测
      </button>
    </div>
    {error && <p className="notice error" role="alert">{error}</p>}
    <ul className="automation-tool-list">
      {tools.map(tool => {
        const row = rows.find(row => row.tool === tool.id);
        const status = row?.status;
        const action = pending[tool.id];
        const failure = issues[tool.id];
        return <li key={tool.id}>
          <div className="table-device">
            <span className="device-mark"><Gamepad2 size={18} aria-hidden="true" /></span>
            <div className="launcher-label"><strong>{tool.name}</strong><p className="small muted">{tool.subtitle}</p>
              <LauncherPath row={row} />
            </div>
          </div>
          <div className="automation-tool-actions">
            {(status || action === "launch") && <span className={"status-pill " + (status === "running" ? "good" : "neutral")} role="status">
              {status === "running" && action !== "launch" && <span className="pulse-dot" aria-hidden="true" />}
              {action === "launch" ? "启动中" : status === "running" ? "运行中" : status === "ready" ? "可启动"
                : "未找到"}
            </span>}
            <button type="button" className="button secondary device-start" aria-label={`启动 ${tool.name}`}
              disabled={loading || !!action || status !== "ready"} onClick={() => void run(tool.id, "launch")}>
              <Play size={15} />启动
            </button>
            <LauncherPathActions row={row} disabled={loading || !!action}
              onChoose={() => void run(tool.id, "choose")} onReset={() => void run(tool.id, "reset")} />
          </div>
          {row?.path && status !== "missing" && (tool.id === "genshin" || tool.id === "starrail") &&
            <GameUpdateStatus key={row.path} tool={tool.id} name={tool.name} revision={revision} disabled={loading || !!action} />}
          {failure && <p className="small device-start-error automation-tool-note" role="alert">{failure}</p>}
        </li>;
      })}
    </ul>
  </section>;
}
