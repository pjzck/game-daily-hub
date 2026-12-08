import { invoke } from "@tauri-apps/api/core";
import { Gamepad2, Monitor, Play, RefreshCw, Settings } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { GameMark, Modal } from "./Accounts";
import { LauncherPath, LauncherPathActions, useLaunchers, type Launchers, type Tool } from "./AutomationTools";
import { GameUpdateStatus } from "./GameUpdateStatus";
import { dateTime, errorMessage, games } from "./model";
import { formatProgressLabel, InlineProgress, type Progress } from "./progress";

type Status = "running" | "starting" | "stopped" | "unknown" | "error";
type EmulatorGame = "arknights" | "reverse1999";
type BindingChoice = number | "none";
type Bindings = Partial<Record<EmulatorGame, BindingChoice>>;

interface Instance {
  index: number;
  name: string;
  androidVersion: string | null;
  status: Status;
  adb: string | null;
  canStart: boolean;
}

const bindingsStorageKey = "game-daily-hub-mumu-bindings-v1";

const statuses: Record<Status, [string, string]> = {
  running: ["运行中", "good"],
  starting: ["启动中", "warning"],
  stopped: ["已停止", "neutral"],
  unknown: ["未知", "neutral"],
  error: ["异常", "warning"],
};

const pathSettingsCatalog: { id: Tool; name: string; subtitle: string }[] = [
  { id: "mumu", name: "MuMu 管理器", subtitle: "MuMuManager.exe" },
  { id: "genshin", name: games.genshin.name, subtitle: "PC 客户端" },
  { id: "starrail", name: games.starrail.name, subtitle: "PC 客户端" },
  { id: "maa", name: "MAA", subtitle: games.arknights.name },
  { id: "m9a", name: "M9A", subtitle: games.reverse1999.name },
];

function sameInstance(left: Instance, right: Instance) {
  return left.index === right.index && left.name === right.name && left.status === right.status &&
    left.androidVersion === right.androidVersion && left.adb === right.adb && left.canStart === right.canStart;
}

function readBindings(): Bindings {
  try {
    const raw = JSON.parse(localStorage.getItem(bindingsStorageKey) ?? "null") as Record<string, unknown> | null;
    if (!raw || typeof raw !== "object") return {};
    const next: Bindings = {};
    for (const game of ["arknights", "reverse1999"] as const) {
      const val = raw[game];
      if (val === "none" || (typeof val === "number" && Number.isInteger(val) && val >= 0)) {
        next[game] = val;
      }
    }
    return next;
  } catch {
    return {};
  }
}

function saveBindings(bindings: Bindings) {
  try {
    localStorage.setItem(bindingsStorageKey, JSON.stringify(bindings));
  } catch {
    // Storage is optional.
  }
}

function resolveBindings(instances: Instance[], saved: Bindings): Record<EmulatorGame, Instance | undefined> {
  const findExplicit = (choice: BindingChoice | undefined) =>
    typeof choice === "number" ? instances.find(instance => instance.index === choice) : undefined;

  let reverse1999: Instance | undefined;
  if (saved.reverse1999 !== "none") {
    reverse1999 = saved.reverse1999 !== undefined
      ? findExplicit(saved.reverse1999)
      : instances.find(instance => /1999|重返/.test(instance.name));
  }

  let arknights: Instance | undefined;
  if (saved.arknights !== "none") {
    if (saved.arknights !== undefined) {
      arknights = findExplicit(saved.arknights);
    } else {
      arknights = instances.find(instance =>
        instance.index !== reverse1999?.index && /(方舟|arknights|maa|主)/i.test(instance.name),
      ) ?? instances.find(instance => instance.index === 0 && instance.index !== reverse1999?.index);
    }
  }

  return { arknights, reverse1999 };
}

function EmulatorGroupCard({
  game,
  tool,
  toolName,
  instance,
  unbound,
  busy,
  starting,
  startErrors,
  launchers,
  onStartInstance,
}: {
  game: EmulatorGame;
  tool: "maa" | "m9a";
  toolName: string;
  instance?: Instance;
  unbound: boolean;
  busy: boolean;
  starting: ReadonlySet<number>;
  startErrors: Record<number, string>;
  launchers: Launchers;
  onStartInstance: (instance: Instance) => Promise<void>;
}) {
  const toolRow = launchers.rows.find(row => row.tool === tool);
  const toolStatus = toolRow?.status;
  const toolPending = launchers.pending[tool];
  const toolIssue = launchers.issues[tool];
  const toolLaunching = toolPending === "launch";
  const toolRunning = toolStatus === "running";
  const toolReady = toolStatus === "ready";

  const isInstStarting = instance ? starting.has(instance.index) || instance.status === "starting" : false;
  const isInstRunning = instance?.status === "running";
  const instCanStart = Boolean(instance && instance.canStart && !isInstStarting && !isInstRunning);
  const instStatusKey: Status = instance ? (starting.has(instance.index) ? "starting" : instance.status) : "unknown";
  const [instLabel, instTone] = statuses[instStatusKey];
  const instError = instance ? startErrors[instance.index] : "";

  const groupBusy = busy || launchers.loading || !!toolPending || isInstStarting;
  const allRunning = (instance ? isInstRunning : false) && toolRunning;
  const canLaunchGroup = instCanStart || (toolReady && !toolLaunching);

  function startGroup() {
    if (instance && instCanStart) void onStartInstance(instance);
    if (toolReady && !toolLaunching) void launchers.run(tool, "launch");
  }

  let primaryActionLabel = "一键启动";
  if (instCanStart && !toolReady) primaryActionLabel = "启动模拟器";
  else if (!instCanStart && toolReady) primaryActionLabel = `启动 ${toolName}`;

  return <section className="panel launch-card" data-game={game} aria-label={`${games[game].name} 启动组`}>
    <header className="launch-card-head">
      <div className="launch-card-title">
        <GameMark game={game} />
        <div>
          <h3>{games[game].name}</h3>
          <p className="small muted">{instance ? `MuMu · ${instance.name} + ${toolName}` : `模拟器 + ${toolName}`}</p>
        </div>
      </div>
      <div className="launch-card-cta">
        {isInstStarting || toolLaunching ? (
          <button type="button" className="button primary" disabled>
            <RefreshCw size={15} className="spin" aria-hidden="true" />启动中…
          </button>
        ) : allRunning ? (
          <span className="status-pill good" role="status">
            <span className="pulse-dot" aria-hidden="true" />全部运行中
          </span>
        ) : canLaunchGroup ? (
          <button type="button" className="button primary" disabled={groupBusy} onClick={startGroup}>
            <Play size={15} aria-hidden="true" />{primaryActionLabel}
          </button>
        ) : toolRunning && !instance ? (
          <span className="status-pill good" role="status">
            <span className="pulse-dot" aria-hidden="true" />{toolName} 运行中
          </span>
        ) : (
          <span className="status-pill neutral" role="status">等待就绪</span>
        )}
      </div>
    </header>

    <div className="launch-rows">
      <div className="launch-row">
        <div className="launch-row-info">
          <Monitor size={15} className="muted" aria-hidden="true" />
          <div className="launch-row-text">
            <strong>{instance ? `MuMu · ${instance.name}` : unbound ? "未绑定 MuMu 实例" : "未检测到 MuMu 实例"}</strong>
            <span className="small muted tabular">
              {instance ? `实例 ${instance.index}` : "可在「配置」中指定"}
            </span>
            {instance?.adb && <span className="adb-chip">{instance.adb}</span>}
          </div>
        </div>
        <div className="launch-row-actions">
          {instance && <span className={"status-pill " + instTone} role="status">
            {!starting.has(instance.index) && instance.status === "running" && <span className="pulse-dot" aria-hidden="true" />}
            {instLabel}
          </span>}
          {instance?.canStart && <button type="button" className="icon-button row-play-btn"
            disabled={busy || !!launchers.pending.mumu || isInstStarting}
            title={`仅启动「${instance.name}」`} aria-label={`仅启动「${instance.name}」`}
            onClick={() => void onStartInstance(instance)}>
            {isInstStarting ? <RefreshCw size={14} className="spin" /> : <Play size={14} />}
          </button>}
        </div>
      </div>

      <div className="launch-row">
        <div className="launch-row-info">
          <Gamepad2 size={15} className="muted" aria-hidden="true" />
          <div className="launch-row-text">
            <strong>{toolName}</strong>
            <span className="small muted">自动化辅助</span>
          </div>
        </div>
        <div className="launch-row-actions">
          {(toolStatus || toolLaunching) && <span className={"status-pill " + (toolRunning ? "good" : "neutral")} role="status">
            {toolRunning && !toolLaunching && <span className="pulse-dot" aria-hidden="true" />}
            {toolLaunching ? "启动中" : toolRunning ? "运行中" : toolReady ? "可启动" : "未找到"}
          </span>}
          {toolReady && <button type="button" className="icon-button row-play-btn"
            disabled={launchers.loading || !!toolPending}
            title={`仅启动 ${toolName}`} aria-label={`仅启动 ${toolName}`}
            onClick={() => void launchers.run(tool, "launch")}>
            <Play size={14} />
          </button>}
        </div>
      </div>
    </div>

    {(instError || toolIssue) && <div className="launch-errors">
      {instError && <p className="small device-start-error" role="alert">{instError}</p>}
      {toolIssue && <p className="small device-start-error" role="alert">{toolIssue}</p>}
    </div>}
  </section>;
}

function PcGameCard({
  game,
  tool,
  launchers,
  onUpdateSettled,
}: {
  game: "genshin" | "starrail";
  tool: "genshin" | "starrail";
  launchers: Launchers;
  onUpdateSettled?: (tool: "genshin" | "starrail", revision: number) => void;
}) {
  const row = launchers.rows.find(entry => entry.tool === tool);
  const status = row?.status;
  const pending = launchers.pending[tool];
  const failure = launchers.issues[tool];
  const launching = pending === "launch";
  const running = status === "running";
  const ready = status === "ready";

  return <section className="panel launch-card" data-game={game} aria-label={`${games[game].name} 启动组`}>
    <header className="launch-card-head">
      <div className="launch-card-title">
        <GameMark game={game} />
        <div>
          <h3>{games[game].name}</h3>
          <p className="small muted">官方桌面客户端</p>
        </div>
      </div>
      <div className="launch-card-cta">
        {launching ? (
          <button type="button" className="button launch-soft" disabled>
            <RefreshCw size={15} className="spin" aria-hidden="true" />启动中…
          </button>
        ) : running ? (
          <span className="status-pill good" role="status">
            <span className="pulse-dot" aria-hidden="true" />运行中
          </span>
        ) : ready ? (
          <button type="button" className="button launch-soft" disabled={launchers.loading || !!pending}
            aria-label={`启动 ${games[game].name}`} onClick={() => void launchers.run(tool, "launch")}>
            <Play size={15} aria-hidden="true" />启动游戏
          </button>
        ) : (
          <span className="status-pill neutral" role="status">未找到</span>
        )}
      </div>
    </header>

    {row?.path && status !== "missing" ? (
      <GameUpdateStatus key={row.path} tool={tool} name={games[game].name}
        revision={launchers.revision} disabled={launchers.loading || !!pending} onSettled={onUpdateSettled} />
    ) : (
      <p className="small muted game-update-row">暂未检测到本地客户端，可在「配置」中添加路径。</p>
    )}

    {failure && <div className="launch-errors">
      <p className="small device-start-error" role="alert">{failure}</p>
    </div>}
  </section>;
}

function LaunchSettingsDialog({
  instances,
  bindings,
  launchers,
  busy,
  onChangeBinding,
  onConfigureTool,
  close,
}: {
  instances: Instance[];
  bindings: Bindings;
  launchers: Launchers;
  busy: boolean;
  onChangeBinding: (game: EmulatorGame, value: BindingChoice | undefined) => void;
  onConfigureTool: (tool: Tool, action: "choose" | "reset") => Promise<void>;
  close: () => void;
}) {
  const anyPending = busy || launchers.loading || Object.values(launchers.pending).some(Boolean);
  const selectValue = (game: EmulatorGame) => {
    const val = bindings[game];
    return val === undefined ? "auto" : String(val);
  };
  const parseValue = (raw: string): BindingChoice | undefined => {
    if (raw === "auto") return undefined;
    if (raw === "none") return "none";
    const num = Number(raw);
    return Number.isInteger(num) ? num : undefined;
  };

  return <Modal className="launch-settings-dialog" title="启动配置" busy={anyPending} close={close}>
    <div className="settings-sections">
      <section className="settings-section" aria-labelledby="binding-settings-heading">
        <h3 id="binding-settings-heading">游戏与 MuMu 实例绑定</h3>
        <p className="small muted">为模拟器游戏指定默认关联的 MuMu 实例，用于卡片内一键启动。</p>
        <div className="field-grid">
          {(["arknights", "reverse1999"] as const).map(game => {
            const current = bindings[game];
            const missingSaved = typeof current === "number" && !instances.some(inst => inst.index === current);
            return <label key={game}>
              {games[game].name}
              <select disabled={anyPending} value={selectValue(game)}
                onChange={event => onChangeBinding(game, parseValue(event.target.value))}>
                <option value="auto">自动匹配</option>
                <option value="none">不绑定实例</option>
                {missingSaved && <option value={String(current)}>实例 {current}（未检测到）</option>}
                {instances.map(inst => <option key={inst.index} value={String(inst.index)}>
                  {inst.name}（实例 {inst.index}）
                </option>)}
              </select>
            </label>;
          })}
        </div>
      </section>

      <section className="settings-section" aria-labelledby="path-settings-heading">
        <h3 id="path-settings-heading">本地程序路径</h3>
        <ul className="settings-path-list">
          {pathSettingsCatalog.map(item => {
            const row = launchers.rows.find(entry => entry.tool === item.id);
            const issue = launchers.issues[item.id];
            return <li key={item.id}>
              <div className="settings-path-info">
                <div className="settings-path-title">
                  <strong>{item.name}</strong>
                  <span className="small muted">{item.subtitle}</span>
                </div>
                <LauncherPath row={row} />
                {issue && <p className="small device-start-error" role="alert">{issue}</p>}
              </div>
              <div className="settings-path-actions">
                <LauncherPathActions row={row} disabled={anyPending}
                  onChoose={() => void onConfigureTool(item.id, "choose")}
                  onReset={() => void onConfigureTool(item.id, "reset")} />
              </div>
            </li>;
          })}
        </ul>
      </section>
    </div>
    <div className="dialog-actions">
      <button type="button" className="button primary" disabled={anyPending} onClick={close}>完成</button>
    </div>
  </Modal>;
}

export function Devices({ active }: { active: boolean }) {
  const [rows, setRows] = useState<Instance[]>([]);
  const [bindings, setBindings] = useState<Bindings>(readBindings);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [starting, setStarting] = useState<ReadonlySet<number>>(() => new Set());
  const [startErrors, setStartErrors] = useState<Record<number, string>>({});
  const [updated, setUpdated] = useState<number>();
  const [error, setError] = useState("");
  const [detectRun, setDetectRun] = useState<{
    targetRevision: number;
    mumuDone: boolean;
    toolsDone: boolean;
    toolsSucceeded: boolean;
    settledUpdates: Set<"genshin" | "starrail">;
    stage: string;
  } | null>(null);
  const prefetched = useRef(false);
  const reading = useRef<Promise<boolean> | null>(null);
  const launchers = useLaunchers(active);
  const loaded = updated !== undefined;

  async function readInstances() {
    setRows(await invoke<Instance[]>("list_mumu_instances"));
    setUpdated(Date.now());
  }

  async function refresh({ showFeedback = false, managerChanged = false } = {}) {
    if (showFeedback) setBusy(true);
    if (managerChanged) {
      await reading.current;
      setRows([]);
      setUpdated(undefined);
      setStartErrors({});
      setError("");
    }
    if (!reading.current) {
      reading.current = readInstances().then(() => {
        setError("");
        return true;
      }, reason => {
        setError(errorMessage(reason) + (!managerChanged && rows.length > 0 ? " 已保留上次列表。" : ""));
        return false;
      }).finally(() => { reading.current = null; });
    }
    const succeeded = await reading.current;
    if (showFeedback) {
      if (succeeded) setStartErrors({});
      setBusy(false);
    }
  }

  async function configureTool(tool: Tool, action: "choose" | "reset") {
    const changed = await launchers.run(tool, action);
    if (changed && tool === "mumu") {
      await refresh({ showFeedback: true, managerChanged: true });
    }
  }

  function updateBinding(game: EmulatorGame, value: BindingChoice | undefined) {
    setBindings(current => {
      const next = { ...current };
      if (value === undefined) delete next[game];
      else next[game] = value;
      saveBindings(next);
      return next;
    });
  }

  function updateInstance(instance: Instance) {
    setRows(current => current.map(row => row.index === instance.index ? instance : row));
    setUpdated(Date.now());
  }

  async function start(row: Instance) {
    const { index, name } = row;
    setStarting(current => new Set(current).add(index));
    setStartErrors(current => ({ ...current, [index]: "" }));
    try {
      await reading.current;
      updateInstance(await invoke<Instance>("start_mumu_instance", { index, name }));
    } catch (reason) {
      let message = errorMessage(reason);
      try {
        const latest = await invoke<Instance[]>("list_mumu_instances");
        const instance = latest.find(entry => entry.index === index && entry.name === name);
        if (instance) updateInstance(instance);
      } catch {
        message += " 暂时无法读取最新状态。";
      }
      setStartErrors(current => ({ ...current, [index]: message }));
    } finally {
      setStarting(current => {
        const next = new Set(current);
        next.delete(index);
        return next;
      });
    }
  }

  useEffect(() => {
    if (!active && prefetched.current) return;
    prefetched.current = true;
    if (!launchers.pending.mumu && starting.size === 0) void refresh();
    if (!Object.values(launchers.pending).some(Boolean)) void launchers.refresh();
  }, [active]);

  useEffect(() => {
    if (!active || !loaded || busy || launchers.pending.mumu) return;
    let checking = false;
    let stopped = false;
    async function checkProcesses() {
      if (checking || reading.current) return;
      checking = true;
      try {
        const result = await invoke<Instance[] | null>("check_mumu_instance_processes");
        if (!result || stopped || reading.current) return;
        setRows(current => {
          const next = result.map(row => starting.has(row.index)
            ? current.find(instance => instance.index === row.index) ?? row : row);
          return next.length === current.length && next.every((row, index) => sameInstance(row, current[index]))
            ? current : next;
        });
      } catch {
        // Keep the last instance list when a status check fails.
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
  }, [active, loaded, busy, launchers.pending.mumu, starting]);

  function startManualDetection() {
    if (busy || launchers.loading) return;
    setDetectRun({
      targetRevision: launchers.revision + 1,
      mumuDone: false,
      toolsDone: false,
      toolsSucceeded: false,
      settledUpdates: new Set(),
      stage: "正在检测 MuMu 实例与本地启动程序…",
    });
    void refresh({ showFeedback: true }).finally(() => {
      setDetectRun(current => current ? { ...current, mumuDone: true, stage: "已完成 MuMu 实例检测" } : null);
    });
    void launchers.refresh(true).then(ok => {
      setDetectRun(current => current ? {
        ...current,
        toolsDone: true,
        toolsSucceeded: ok,
        stage: ok ? "已完成本地工具路径检测" : "本地工具路径检测失败",
      } : null);
    });
  }

  function handlePcUpdateSettled(tool: "genshin" | "starrail", settledRevision: number) {
    setDetectRun(current => {
      if (!current || settledRevision !== current.targetRevision || current.settledUpdates.has(tool)) {
        return current;
      }
      const next = new Set(current.settledUpdates);
      next.add(tool);
      return {
        ...current,
        settledUpdates: next,
        stage: `已完成 ${games[tool].name} 更新检查`,
      };
    });
  }

  const activePcTools = (["genshin", "starrail"] as const).filter(tool => {
    const row = launchers.rows.find(entry => entry.tool === tool);
    return Boolean(row?.path && row.status !== "missing");
  });

  const detectProgress: Progress | null = detectRun ? (() => {
    const pcCount = detectRun.toolsDone && !detectRun.toolsSucceeded ? 0 : activePcTools.length;
    const total = 2 + pcCount;
    const completed = (detectRun.mumuDone ? 1 : 0) + (detectRun.toolsDone ? 1 : 0) + Math.min(detectRun.settledUpdates.size, pcCount);
    return { completed, total, label: detectRun.stage };
  })() : null;

  useEffect(() => {
    if (!detectRun || !detectRun.mumuDone || !detectRun.toolsDone) return;
    const expectedCount = detectRun.toolsSucceeded ? activePcTools.length : 0;
    if (detectRun.settledUpdates.size >= expectedCount) {
      const timer = window.setTimeout(() => setDetectRun(null), 260);
      return () => window.clearTimeout(timer);
    }
  }, [detectRun, activePcTools.length]);

  const detecting = detectRun !== null || busy || launchers.loading;
  const resolved = resolveBindings(rows, bindings);
  const boundIndices = new Set(
    [resolved.arknights?.index, resolved.reverse1999?.index].filter((value): value is number => value !== undefined),
  );
  const otherInstances = rows.filter(row => !boundIndices.has(row.index));
  const runningInstancesCount = rows.filter(row => row.status === "running").length;
  const runningToolsCount = launchers.rows.filter(row => row.tool !== "mumu" && row.status === "running").length;
  const totalRunning = runningInstancesCount + runningToolsCount;

  return <>
    <header className="page-header">
      <div>
        <h1>设备与工具</h1>
        <p className="muted tabular">
          {updated
            ? `运行中 ${totalRunning} 项 · 上次检测 ${dateTime.format(updated)}`
            : "本地客户端、模拟器与自动化工具"}
        </p>
      </div>
      <div className="device-page-actions">
        <button type="button" className="button secondary" onClick={() => setSettingsOpen(true)}>
          <Settings size={15} aria-hidden="true" />配置
        </button>
        <button type="button" className="button secondary tabular"
          onClick={startManualDetection}
          disabled={detecting || Object.values(launchers.pending).some(Boolean) || starting.size > 0}>
          <RefreshCw size={15} className={detecting ? "spin" : ""} />
          {detecting ? formatProgressLabel(detectProgress, "检测中…", "检测中") : "刷新检测"}
        </button>
      </div>
    </header>

    {detectRun && <InlineProgress progress={detectProgress} fallback="正在检测模拟器与本地工具…" />}

    {launchers.error && <div className="notice error" role="alert">{launchers.error}</div>}
    {launchers.issues.mumu && <div className="notice error" role="alert">{launchers.issues.mumu}</div>}
    {error && <div className="notice error" role="alert">{error}</div>}

    <section className="launch-group-box" aria-labelledby="mobile-groups-heading">
      <div className="launch-group-header">
        <h2 id="mobile-groups-heading">手游 · 模拟器与辅助</h2>
        <span className="small muted tabular">2 组</span>
      </div>
      <div className="launch-groups-grid">
        <EmulatorGroupCard
          game="arknights"
          tool="maa"
          toolName="MAA"
          instance={resolved.arknights}
          unbound={bindings.arknights === "none"}
          busy={busy}
          starting={starting}
          startErrors={startErrors}
          launchers={launchers}
          onStartInstance={start}
        />
        <EmulatorGroupCard
          game="reverse1999"
          tool="m9a"
          toolName="M9A"
          instance={resolved.reverse1999}
          unbound={bindings.reverse1999 === "none"}
          busy={busy}
          starting={starting}
          startErrors={startErrors}
          launchers={launchers}
          onStartInstance={start}
        />
      </div>
    </section>

    <section className="launch-group-box" aria-labelledby="pc-games-heading">
      <div className="launch-group-header">
        <h2 id="pc-games-heading">PC 客户端</h2>
        <span className="small muted tabular">2 款</span>
      </div>
      <div className="launch-groups-grid">
        <PcGameCard game="genshin" tool="genshin" launchers={launchers} onUpdateSettled={handlePcUpdateSettled} />
        <PcGameCard game="starrail" tool="starrail" launchers={launchers} onUpdateSettled={handlePcUpdateSettled} />
      </div>
    </section>

    {otherInstances.length > 0 && <section className="launch-group-box" aria-labelledby="other-mumu-heading">
      <div className="launch-group-header">
        <h2 id="other-mumu-heading">其他模拟器</h2>
        <span className="small muted tabular">{otherInstances.length} 个实例</span>
      </div>
      <div className="other-mumu-grid">
        {otherInstances.map(row => {
          const isStarting = starting.has(row.index);
          const [label, tone] = statuses[isStarting ? "starting" : row.status];
          const startError = startErrors[row.index];
          return <div className="panel other-mumu-card" key={row.index}>
            <div className="launch-row-info">
              <Monitor size={15} className="muted" aria-hidden="true" />
              <div className="launch-row-text">
                <strong>{row.name}</strong>
                <span className="small muted tabular">实例 {row.index}</span>
                {row.adb && <span className="adb-chip">{row.adb}</span>}
              </div>
            </div>
            <div className="launch-row-actions">
              <span className={"status-pill " + tone} role="status">
                {!isStarting && row.status === "running" && <span className="pulse-dot" aria-hidden="true" />}
                {label}
              </span>
              {row.canStart && <button type="button" className="button secondary slot-btn"
                disabled={busy || !!launchers.pending.mumu || isStarting}
                aria-label={`启动「${row.name}」`} onClick={() => void start(row)}>
                {isStarting ? <RefreshCw size={13} className="spin" /> : <Play size={13} />}启动
              </button>}
            </div>
            {startError && <p className="small device-start-error other-mumu-error" role="alert">{startError}</p>}
          </div>;
        })}
      </div>
    </section>}

    {settingsOpen && <LaunchSettingsDialog
      instances={rows}
      bindings={bindings}
      launchers={launchers}
      busy={busy || starting.size > 0}
      onChangeBinding={updateBinding}
      onConfigureTool={configureTool}
      close={() => setSettingsOpen(false)}
    />}
  </>;
}
