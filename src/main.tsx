import { invoke } from "@tauri-apps/api/core";
import { ArrowUpDown, Bell, CheckCircle2, CircleAlert, LayoutGrid, Link2, Monitor, Plus, ReceiptText, RefreshCw, Sparkles, UsersRound } from "lucide-react";
import { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { AccountCard, AccountDialog, AccountMemoDialog, Modal, NoAccounts } from "./Accounts";
import { BattleRecordsDialog } from "./BattleRecords";
import { CharactersDialog } from "./Characters";
import { Devices } from "./Devices";
import { Gacha, type GachaTarget } from "./Gacha";
import { Ledger } from "./Ledger";
import { createProgressChannel, formatProgressLabel, InlineProgress, type Progress } from "./progress";
import { ReminderNotice, RemindersPage, useReminders } from "./Reminders";
import { errorMessage, games, type Account, type Game } from "./model";
import "./styles.css";

type View = "accounts" | "devices" | "gacha" | "ledger" | "reminders";
type FollowFilter = "all" | "followed" | "unfollowed";
type VisibilityFilter = "visible" | "all" | "hidden";
type CardChange = { type: "follow"; followed: boolean } | { type: "move"; targetId: string } | { type: "visibility"; hidden: boolean };
const pages = [
  { id: "accounts", title: "账号总览", Icon: LayoutGrid },
  { id: "devices", title: "设备与工具", Icon: Monitor },
  { id: "ledger", title: "游戏记账本", Icon: ReceiptText },
  { id: "reminders", title: "到期提醒", Icon: Bell },
  { id: "gacha", title: "抽卡记录", Icon: Sparkles },
] as const;

function AccountSkeletons() {
  return <div className="account-grid" role="status" aria-label="正在读取本地账号">
    {[0, 1, 2].map(index => <div className="panel account-card skeleton-card" key={index} aria-hidden="true">
      <div className="skeleton-shimmer skeleton-line medium" />
      <div className="skeleton-shimmer skeleton-line short" />
      <div className="skeleton-shimmer skeleton-block" />
      <div className="skeleton-shimmer skeleton-line short" />
    </div>)}
  </div>;
}

function App() {
  const [view, setView] = useState<View>("accounts");
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [filter, setFilter] = useState<Game | "all">("all");
  const [followFilter, setFollowFilter] = useState<FollowFilter>("all");
  const [visibility, setVisibility] = useState<VisibilityFilter>("visible");
  const [arranging, setArranging] = useState(false);
  const [cardSaving, setCardSaving] = useState(false);
  const [dragging, setDragging] = useState<string>();
  const [dropTarget, setDropTarget] = useState<string>();
  const [gachaTarget, setGachaTarget] = useState<GachaTarget | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState<{ id?: string } | null>(null);
  const [refreshProgress, setRefreshProgress] = useState<Progress | null>(null);
  const [error, setError] = useState("");
  const [editing, setEditing] = useState<Account | null>();
  const [memoAccount, setMemoAccount] = useState<Account>();
  const [battleAccount, setBattleAccount] = useState<Account>();
  const [characterAccount, setCharacterAccount] = useState<Account>();
  const [removing, setRemoving] = useState<Account>();
  const [removeBusy, setRemoveBusy] = useState(false);
  const [removeError, setRemoveError] = useState("");
  const reminders = useReminders();
  const displayed = accounts.filter(account =>
    (filter === "all" || account.role.game === filter) &&
    (followFilter === "all" || account.followed === (followFilter === "followed")) &&
    (visibility === "all" || account.hidden === (visibility === "hidden")),
  );
  const hiddenCount = accounts.filter(account => account.hidden).length;
  const draggedIndex = displayed.findIndex(account => account.id === dragging);
  const accountBusy = loading || refreshing !== null || cardSaving;
  const linked = accounts.filter(account => account.source === "miyoushe");
  const issues = linked.filter(account => account.issue);

  async function loadAccounts() {
    setLoading(true);
    setError("");
    try {
      setAccounts(await invoke<Account[]>("list_accounts"));
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setLoading(false);
    }
  }
  useEffect(() => { void loadAccounts(); }, []);

  async function refresh(id?: string) {
    if (accountBusy) return;
    setRefreshing({ id });
    setRefreshProgress(null);
    setError("");
    try {
      const onProgress = createProgressChannel(setRefreshProgress);
      setAccounts(await (id
        ? invoke<Account[]>("refresh_account", { id, onProgress })
        : invoke<Account[]>("refresh_accounts", { onProgress })));
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setRefreshing(null);
      setRefreshProgress(null);
    }
  }

  async function updateCard(id: string, change: CardChange) {
    if (accountBusy) return;
    setCardSaving(true);
    setError("");
    try {
      setAccounts(await invoke<Account[]>("update_account_card", { id, change }));
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setCardSaving(false);
    }
  }

  function endDrag() {
    setDragging(undefined);
    setDropTarget(undefined);
  }

  function openGacha(account: Account) {
    const { game, uid } = account.role;
    if (game !== "genshin" && game !== "starrail") return;
    setGachaTarget({ game, uid });
    setView("gacha");
  }

  async function remove() {
    if (!removing) return;
    setRemoveBusy(true);
    setRemoveError("");
    try {
      setAccounts(await invoke<Account[]>("remove_account", { id: removing.id }));
      setRemoving(undefined);
      setFilter("all");
    } catch (reason) {
      setRemoveError(errorMessage(reason));
    } finally {
      setRemoveBusy(false);
    }
  }

  return <div className="shell">
    <aside className="sidebar">
      <div className="brand"><span className="brand-mark"><LayoutGrid size={22} /></span>
        <div><strong>Game Daily Hub</strong><span>游戏日常管理</span></div>
      </div>
      <nav aria-label="主导航">
        {pages.map(({ id, title, Icon }) => <button key={id} className="nav-button"
          aria-current={view === id ? "page" : undefined} onClick={() => {
            if (id === "gacha" && view !== "gacha") setGachaTarget(null);
            setView(id);
          }}>
          <Icon size={19} />{title}
          {id === "reminders" && reminders.expiring.length > 0 && <span className="nav-count"
            aria-label={`${reminders.expiring.length} 项即将到期`}>{reminders.expiring.length}</span>}
        </button>)}
      </nav>
      <div className="sidebar-footer"><span className="indicator" />本地工作区</div>
    </aside>
    <main className="main">
      <div hidden={view !== "devices"}><Devices active={view === "devices"} /></div>
      {view === "devices" ? null : view === "gacha" ? <Gacha accounts={accounts} target={gachaTarget} /> :
        view === "ledger" ? <Ledger /> : view === "reminders" ? <RemindersPage data={reminders} /> : <>
        <header className="page-header">
          <div><h1>账号总览</h1><p className="muted">角色资料与每日状态</p></div>
          <div className="page-actions">
            <button className="button secondary tabular" onClick={() => void refresh()} disabled={!linked.length || accountBusy}>
              <RefreshCw size={17} className={refreshing && !refreshing.id ? "spin" : undefined} />
              {refreshing && !refreshing.id ? formatProgressLabel(refreshProgress, "刷新中…", "刷新中") : "刷新全部"}
            </button>
            <button className="button primary" onClick={() => setEditing(null)} disabled={accountBusy}><Plus size={18} />添加账号</button>
          </div>
        </header>
        {refreshing && !refreshing.id && (
          <InlineProgress progress={refreshProgress} fallback="正在同步米游社账号状态…" />
        )}
        <ReminderNotice entries={reminders.expiring} open={() => setView("reminders")} />
        {error && <div className="notice error" role="alert">{error}<button className="text-button" onClick={loadAccounts}>重新读取</button></div>}
        <div className="overview-bar">
          <section className="panel overview-primary" aria-label="账号规模">
            <div>
              <div className="overview-primary-main">
                <UsersRound size={19} className="muted" aria-hidden="true" />
                <strong>{accounts.length}</strong>
                <span className="muted small">个游戏账号</span>
              </div>
              <div className="overview-primary-meta">
                <span><Link2 size={13} aria-hidden="true" style={{ verticalAlign: "-2px", marginRight: 4 }} />已连接米游社 {linked.length}</span>
                <span>手动记录 {accounts.length - linked.length}</span>
              </div>
            </div>
            {accounts.length > 0 && <div className="overview-ratio" aria-hidden="true">
              <span className="small muted tabular">在线同步 {Math.round((linked.length / accounts.length) * 100)}%</span>
              <div className="overview-ratio-track">
                <div className="overview-ratio-fill" style={{ width: `${Math.round((linked.length / accounts.length) * 100)}%` }} />
              </div>
            </div>}
          </section>
          <section className="panel overview-status" aria-label="连接状态">
            <div className="overview-status-info">
              <span className={"overview-status-icon " + (issues.length > 0 ? "warning" : linked.length > 0 ? "good" : "neutral")}>
                {issues.length > 0 ? <CircleAlert size={18} aria-hidden="true" /> : <CheckCircle2 size={18} aria-hidden="true" />}
              </span>
              <div>
                <strong>{issues.length > 0 ? `${issues.length} 个连接待处理` : linked.length > 0 ? "米游社连接正常" : "本地工作区就绪"}</strong>
                <p>{issues.length > 0 ? "部分角色需刷新或重新扫码" : linked.length > 0 ? "所有已绑角色可随时同步便笺" : "点击右上角添加账号开始使用"}</p>
              </div>
            </div>
          </section>
        </div>
        <div className="section-heading"><h2>账号卡片</h2></div>
        {accounts.length > 0 && <div className="filter-bar">
          <div className="pill-group" role="group" aria-label="筛选游戏">
            <button type="button" className="pill-button" aria-pressed={filter === "all"} onClick={() => setFilter("all")}>全部</button>
            {Object.entries(games).map(([key, game]) => <button key={key} type="button" className="pill-button"
              aria-pressed={filter === key} onClick={() => setFilter(key as Game)}>{game.name}</button>)}
          </div>
          <div className="card-controls">
            <select aria-label="筛选关注状态" value={followFilter} onChange={event => setFollowFilter(event.target.value as FollowFilter)}>
              <option value="all">全部关注状态</option>
              <option value="followed">已关注</option>
              <option value="unfollowed">未关注</option>
            </select>
            <select aria-label="筛选卡片显示状态" value={visibility} onChange={event => setVisibility(event.target.value as VisibilityFilter)}>
              <option value="visible">已显示</option>
              <option value="all">全部卡片</option>
              <option value="hidden">仅看隐藏{hiddenCount > 0 ? ` (${hiddenCount})` : ""}</option>
            </select>
            <button type="button" className="button secondary" aria-pressed={arranging}
              disabled={accountBusy || (!arranging && displayed.length < 2)} onClick={() => {
                endDrag();
                setArranging(value => !value);
              }}>
              <ArrowUpDown size={15} />{arranging ? "完成排序" : "调整顺序"}
            </button>
          </div>
        </div>}
        {loading ? <AccountSkeletons /> :
          accounts.length === 0 ? <NoAccounts add={() => setEditing(null)} /> :
          displayed.length === 0 ? <div className="notice">当前筛选下没有账号。
            {visibility === "visible" && hiddenCount > 0 && <button className="text-button" type="button" onClick={() => {
              setVisibility("hidden");
              setFilter("all");
              setFollowFilter("all");
            }}>查看隐藏卡片</button>}
          </div> :
          <section className="account-grid" aria-label="账号列表" aria-busy={accountBusy} onDragLeave={event => {
            if (!(event.relatedTarget instanceof Node) || !event.currentTarget.contains(event.relatedTarget)) {
              setDropTarget(undefined);
            }
          }}>
            {displayed.map((account, index) => {
              const move = (neighbor: Account | undefined) => neighbor && (() => {
                void updateCard(account.id, { type: "move", targetId: neighbor.id });
              });
              const supportsGameRecords = account.role.uid && (account.role.game === "genshin" || account.role.game === "starrail");
              const linkedGame = supportsGameRecords && account.source === "miyoushe" && account.connection;
              return <AccountCard key={account.id} index={index} account={account} busy={accountBusy}
                refreshing={refreshing?.id === account.id}
                refreshProgress={refreshing?.id === account.id ? refreshProgress : null}
                order={arranging ? {
                  earlier: move(displayed[index - 1]),
                  later: move(displayed[index + 1]),
                  dragging: account.id === dragging,
                  startDrag: () => setDragging(account.id),
                  endDrag,
                  dragOver: draggedIndex >= 0 ? () => setDropTarget(index === draggedIndex ? undefined : account.id) : undefined,
                  dropPosition: dropTarget === account.id && draggedIndex >= 0 ? (draggedIndex < index ? "after" : "before") : undefined,
                  drop: source => {
                    if (source === dragging && source !== account.id) {
                      void updateCard(source, { type: "move", targetId: account.id });
                    }
                    endDrag();
                  },
                } : undefined}
                onFollow={() => { void updateCard(account.id, { type: "follow", followed: !account.followed }); }}
                onMemo={() => setMemoAccount(account)}
                onVisibility={() => { void updateCard(account.id, { type: "visibility", hidden: !account.hidden }); }}
                onEdit={() => setEditing(account)}
                onRemove={() => { setRemoveError(""); setRemoving(account); }}
                onRefresh={account.source === "miyoushe" && account.connection ? () => void refresh(account.id) : undefined}
                onGacha={supportsGameRecords ? () => openGacha(account) : undefined}
                onBattle={linkedGame ? () => setBattleAccount(account) : undefined}
                onCharacters={linkedGame ? () => setCharacterAccount(account) : undefined} />;
            })}
          </section>}
      </>}
    </main>
    {battleAccount && <BattleRecordsDialog key={battleAccount.id} account={battleAccount} close={() => setBattleAccount(undefined)} />}
    {characterAccount && <CharactersDialog key={characterAccount.id} account={characterAccount} close={() => setCharacterAccount(undefined)} />}
    {memoAccount && <AccountMemoDialog account={memoAccount} close={() => setMemoAccount(undefined)} saved={result => {
      setAccounts(result);
      setMemoAccount(undefined);
    }} />}
    {editing !== undefined && <AccountDialog account={editing} close={() => setEditing(undefined)} saved={result => {
      setAccounts(result);
      setFilter("all");
      setFollowFilter("all");
      if (!editing) setVisibility("visible");
      setError("");
      setEditing(undefined);
    }} />}
    {removing && <Modal title={removing.connection ? "断开米游社连接" : "移除账号"} busy={removeBusy}
      close={() => setRemoving(undefined)}>
      <p className="form-description">{removing.connection
        ? "将移除该连接的 " + accounts.filter(account => account.connection === removing.connection).length + " 张卡片及本地凭据。"
        : "移除「" + removing.role.name + "」的本地卡片？"}</p>
      {removeError && <p className="notice error" role="alert">{removeError}</p>}
      <div className="dialog-actions">
        <button className="button secondary" onClick={() => setRemoving(undefined)} disabled={removeBusy}>取消</button>
        <button className="button danger" onClick={remove} disabled={removeBusy}>{removing.connection ? "断开连接" : "移除账号"}</button>
      </div>
    </Modal>}
  </div>;
}

createRoot(document.getElementById("root")!).render(<App />);
