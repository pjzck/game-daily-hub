import { invoke } from "@tauri-apps/api/core";
import { ArrowUpRight, ChevronLeft, ChevronRight, RefreshCw, Sparkles, Upload } from "lucide-react";
import { useEffect, useRef, useState, type ChangeEvent } from "react";
import { EmptyState, GameMark } from "./Accounts";
import { errorMessage, games, type Account } from "./model";
import { createProgressChannel, formatProgressLabel, InlineProgress, type Progress } from "./progress";
import type { SubCategoryTone } from "./reminderSchedule";

type GachaGame = "genshin" | "starrail";
type ViewMode = "overview" | "records";

export interface GachaTarget {
  game: GachaGame;
  uid: string;
}

interface FiveStarHit {
  name: string;
  pity: number;
  time: string;
}

interface PoolSummary {
  pool: string;
  total: number;
  fiveStar: number;
  fourStar: number;
  knownRank: number;
  pity: number;
  averagePity: number | null;
  fiveStars: FiveStarHit[];
}

interface Archive extends GachaTarget {
  total: number;
  fiveStar: number;
  knownRank: number;
  pools: Record<string, number>;
  poolStats?: PoolSummary[];
}

interface Pull {
  id: string;
  pool: string;
  name: string;
  rank: number | null;
  time: string;
}

interface Page {
  rows: Pull[];
  total: number;
}

interface ImportResult {
  archives: Archive[];
  added: number;
  duplicates: number;
  skipped: number;
}

interface PoolConfig {
  name: string;
  badge: string;
  tone: SubCategoryTone;
  cap: number;
  soft: number;
  order: number;
}

const poolMeta: Record<GachaGame, Record<string, PoolConfig>> = {
  genshin: {
    "301": { name: "角色活动祈愿", badge: "角色池", tone: "character", cap: 90, soft: 74, order: 1 },
    "302": { name: "武器活动祈愿", badge: "武器池", tone: "weapon", cap: 80, soft: 63, order: 2 },
    "500": { name: "集录祈愿", badge: "集录池", tone: "special", cap: 90, soft: 74, order: 3 },
    "200": { name: "常驻祈愿", badge: "常驻池", tone: "standard", cap: 90, soft: 74, order: 4 },
    "100": { name: "新手祈愿", badge: "新手池", tone: "standard", cap: 20, soft: 20, order: 5 },
  },
  starrail: {
    "11": { name: "角色活动跃迁", badge: "角色池", tone: "character", cap: 90, soft: 74, order: 1 },
    "12": { name: "光锥活动跃迁", badge: "光锥池", tone: "weapon", cap: 80, soft: 66, order: 2 },
    "21": { name: "角色联动跃迁", badge: "联动池", tone: "special", cap: 90, soft: 74, order: 3 },
    "22": { name: "光锥联动跃迁", badge: "联动光锥", tone: "special", cap: 80, soft: 66, order: 4 },
    "1": { name: "常驻跃迁", badge: "常驻池", tone: "standard", cap: 90, soft: 74, order: 5 },
    "2": { name: "始发跃迁", badge: "新手池", tone: "standard", cap: 50, soft: 50, order: 6 },
  },
};

const defaultPoolConfig = (pool: string): PoolConfig => ({
  name: "卡池 " + pool,
  badge: "其他",
  tone: "standard",
  cap: 90,
  soft: 74,
  order: 99,
});

const getPoolConfig = (game: GachaGame, pool: string): PoolConfig =>
  poolMeta[game][pool] ?? defaultPoolConfig(pool);

const archiveKey = (archive: GachaTarget) => archive.game + ":" + archive.uid;
const poolName = (game: GachaGame, pool: string) => getPoolConfig(game, pool).name;
const pageSize = 50;

function hitLuck(pity: number, config: PoolConfig): "early" | "normal" | "high" {
  if (pity <= Math.floor(config.cap * 0.5)) return "early";
  if (pity >= config.soft) return "high";
  return "normal";
}

function overallAveragePity(archive: Archive): string {
  const stats = archive.poolStats ?? [];
  let hits = 0;
  let totalPity = 0;
  for (const stat of stats) {
    if (stat.fiveStar > 0 && stat.averagePity !== null) {
      hits += stat.fiveStar;
      totalPity += stat.averagePity * stat.fiveStar;
    }
  }
  return hits > 0 ? `${(totalPity / hits).toFixed(1)} 抽` : "—";
}

export function Gacha({ accounts, target }: { accounts: Account[]; target: GachaTarget | null }) {
  const picker = useRef<HTMLInputElement>(null);
  const [archives, setArchives] = useState<Archive[]>([]);
  const [selected, setSelected] = useState(() => target ? archiveKey(target) : "");
  const [viewMode, setViewMode] = useState<ViewMode>("overview");
  const [pool, setPool] = useState("");
  const [minRank, setMinRank] = useState<number | null>(null);
  const [offset, setOffset] = useState(0);
  const [page, setPage] = useState<Page>({ rows: [], total: 0 });
  const [loading, setLoading] = useState(true);
  const [importing, setImporting] = useState(false);
  const [syncing, setSyncing] = useState(false);
  const [syncProgress, setSyncProgress] = useState<Progress | null>(null);
  const [pageLoading, setPageLoading] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [revision, setRevision] = useState(0);

  const linkedGenshin = accounts.filter(account => account.source === "miyoushe" && account.connection && account.role.game === "genshin" && account.role.uid);
  const choices = new Map<string, GachaTarget>(archives.map(entry => [archiveKey(entry), entry]));
  for (const { role } of linkedGenshin) {
    const entry: GachaTarget = { game: "genshin", uid: role.uid };
    choices.set(archiveKey(entry), entry);
  }
  for (const { role } of accounts) {
    if (role.game === "starrail" && role.uid) {
      const entry: GachaTarget = { game: "starrail", uid: role.uid };
      choices.set(archiveKey(entry), entry);
    }
  }
  if (target) choices.set(archiveKey(target), target);

  const shown = choices.get(selected) ?? choices.values().next().value;
  const archive = shown && archives.find(entry => archiveKey(entry) === archiveKey(shown));
  const syncAccount = shown?.game === "genshin" ? linkedGenshin.find(account => account.role.uid === shown.uid) : undefined;
  const syncStarrail = shown?.game === "starrail";
  const canSync = Boolean(syncAccount || syncStarrail);

  useEffect(() => {
    void invoke<Archive[]>("list_gacha").then(setArchives).catch(reason => setError(errorMessage(reason)))
      .finally(() => setLoading(false));
  }, []);

  const game = archive?.game;
  const uid = archive?.uid;
  useEffect(() => {
    if (!game || !uid || viewMode !== "records") return;
    let active = true;
    setPageLoading(true);
    void invoke<Page>("gacha_page", { game, uid, pool: pool || null, minRank, offset })
      .then(value => { if (active) setPage(value); })
      .catch(reason => {
        if (active) {
          setPage({ rows: [], total: 0 });
          setError(errorMessage(reason));
        }
      })
      .finally(() => { if (active) setPageLoading(false); });
    return () => { active = false; };
  }, [game, uid, pool, minRank, offset, revision, viewMode]);

  async function importFile(event: ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    event.target.value = "";
    if (!file) return;
    setImporting(true);
    setError("");
    setNotice("");
    try {
      if (file.size > 20 * 1024 * 1024) throw new Error("请选择 20 MB 以内的抽卡记录文件。");
      const result = await invoke<ImportResult>("import_gacha", { content: await file.text() });
      setArchives(result.archives);
      setOffset(0);
      setRevision(current => current + 1);
      setNotice(
        "新增 " + result.added + " 条，跳过 " + result.duplicates + " 条重复记录" +
        (result.skipped ? "，忽略 " + result.skipped + " 条无效记录。" : "。"),
      );
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setImporting(false);
    }
  }

  async function syncHistory() {
    if (!shown || !canSync || syncing || importing) return;
    setSelected(archiveKey(shown));
    setSyncing(true);
    setSyncProgress(null);
    setError("");
    setNotice("");
    try {
      const onProgress = createProgressChannel(setSyncProgress);
      const result = syncAccount
        ? await invoke<ImportResult>("sync_genshin_wishes", { id: syncAccount.id, onProgress })
        : await invoke<ImportResult>("sync_starrail_warps", { uid: shown.uid, onProgress });
      setArchives(result.archives);
      setPool("");
      setMinRank(null);
      setOffset(0);
      setRevision(current => current + 1);
      setNotice(result.added || result.duplicates
        ? `同步完成，新增 ${result.added} 条，跳过 ${result.duplicates} 条重复记录。`
        : "同步完成，所查卡池暂无可读取的记录。");
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setSyncing(false);
      setSyncProgress(null);
    }
  }

  function archiveLabel(entry: GachaTarget) {
    const account = accounts.find(account => account.role.game === entry.game && account.role.uid === entry.uid);
    return games[entry.game].name + (account ? " · " + account.role.name : "") + " · UID " + entry.uid;
  }

  const orderedPoolEntries = archive
    ? Object.entries(archive.pools).sort(([left], [right]) => {
        const diff = getPoolConfig(archive.game, left).order - getPoolConfig(archive.game, right).order;
        return diff || left.localeCompare(right);
      })
    : [];

  const orderedPoolStats: PoolSummary[] = archive
    ? [...(archive.poolStats ?? [])].sort((left, right) => {
        const diff = getPoolConfig(archive.game, left.pool).order - getPoolConfig(archive.game, right.pool).order;
        return diff || left.pool.localeCompare(right.pool);
      })
    : [];

  function openPoolRecords(targetPool: string) {
    setPool(targetPool);
    setMinRank(null);
    setOffset(0);
    setViewMode("records");
  }

  return <>
    <header className="page-header">
      <div><h1>抽卡记录</h1><p className="muted">原神祈愿与崩铁跃迁</p></div>
      <input type="file" accept=".json,application/json" ref={picker} onChange={importFile} hidden />
      <div className="page-actions">
        {canSync && <button className="button primary tabular" onClick={syncHistory} disabled={syncing || importing || loading}>
          <RefreshCw size={17} className={syncing ? "spin" : undefined} />
          {syncing ? formatProgressLabel(syncProgress, "同步中…", "同步中") : syncStarrail ? "同步跃迁" : "同步祈愿"}
        </button>}
        <button className={"button " + (canSync ? "secondary" : "primary")} onClick={() => picker.current?.click()} disabled={importing || syncing || loading}>
          <Upload size={17} />{importing ? "导入中…" : "导入记录"}
        </button>
      </div>
    </header>
    {syncing && (
      <InlineProgress
        progress={syncProgress}
        fallback={syncStarrail ? "正在同步崩铁跃迁记录…" : "正在同步原神祈愿记录…"}
      />
    )}
    {error && <p className="notice error" role="alert">{error}</p>}
    {notice && <p className="notice success" role="status">{notice}</p>}

    {!loading && shown && <div className="panel archive-header" data-game={shown.game}>
      <div className="archive-selector">
        <GameMark game={shown.game} />
        <label>账号
          <select value={archiveKey(shown)} disabled={syncing || importing} onChange={event => {
            setSelected(event.target.value);
            setPool("");
            setMinRank(null);
            setOffset(0);
            setError("");
            setNotice("");
          }}>
            {[...choices.values()].map(entry => <option key={archiveKey(entry)} value={archiveKey(entry)}>{archiveLabel(entry)}</option>)}
          </select>
        </label>
      </div>
      {archive && <div className="archive-stats">
        <div className="archive-stat"><span>已存记录</span><strong>{archive.total}</strong></div>
        <div className="archive-stat"><span>已识别五星</span><strong className="gold">{archive.knownRank ? archive.fiveStar : "—"}</strong></div>
        <div className="archive-stat"><span>平均出金</span><strong>{overallAveragePity(archive)}</strong></div>
        <div className="archive-stat"><span>五星占比</span><strong>{archive.knownRank > 0 ? `${((archive.fiveStar / archive.knownRank) * 100).toFixed(2)}%` : "—"}</strong></div>
      </div>}
    </div>}

    {archive && <div className="gacha-toolbar">
      <div className="segments gacha-modes" role="group" aria-label="抽卡记录视图">
        <button type="button" aria-pressed={viewMode === "overview"} onClick={() => setViewMode("overview")}>卡池总览</button>
        <button type="button" aria-pressed={viewMode === "records"} onClick={() => setViewMode("records")}>抽卡明细</button>
      </div>
      <span className="small muted tabular">
        共 {orderedPoolStats.length || orderedPoolEntries.length} 个卡池 · {archive.total} 条记录
      </span>
    </div>}

    {archive ? (
      viewMode === "overview" ? (
        <section className="launch-group-box gacha-overview-box" aria-labelledby="gacha-pools-heading">
          <div className="launch-group-header">
            <h2 id="gacha-pools-heading">分卡池保底与出金统计</h2>
            <span className="small muted tabular">{orderedPoolStats.length} 个卡池</span>
          </div>
          {orderedPoolStats.length > 0 ? (
            <div className="gacha-pool-grid">
              {orderedPoolStats.map(stat => {
                const config = getPoolConfig(archive.game, stat.pool);
                const pct = Math.min(100, Math.round((stat.pity / config.cap) * 100));
                const nearSoft = stat.pity >= config.soft;
                return (
                  <article className="panel gacha-pool-card" data-game={archive.game} key={stat.pool}>
                    <header className="gacha-pool-head">
                      <div>
                        <div className="reminder-item-top">
                          <span className="subcat-tag" data-tone={config.tone}>{config.badge}</span>
                          <h3>{config.name}</h3>
                        </div>
                        <p className="small muted tabular">累计 {stat.total} 抽</p>
                      </div>
                      <button type="button" className="button secondary slot-btn" onClick={() => openPoolRecords(stat.pool)}>
                        查看明细<ArrowUpRight size={13} aria-hidden="true" />
                      </button>
                    </header>

                    <div className="gacha-pity-well">
                      <div className="resource">
                        <div className="resource-value">
                          <span>当前已垫</span>
                          <span className="tabular">
                            <strong>{stat.pity}</strong>
                            <span className="muted"> / {config.cap} 抽</span>
                          </span>
                        </div>
                        <div className="meter-track" role="progressbar" aria-label={`${config.name}当前已垫`}
                          aria-valuemin={0} aria-valuemax={config.cap} aria-valuenow={Math.min(stat.pity, config.cap)}>
                          <div className="meter-fill" data-caution={nearSoft || undefined} style={{ width: `${pct}%` }} />
                        </div>
                      </div>
                      <div className="gacha-pity-metrics tabular">
                        <div>
                          <span className="muted">五星</span>
                          <strong className="gold">{stat.knownRank ? stat.fiveStar : "—"}</strong>
                        </div>
                        <div>
                          <span className="muted">平均出金</span>
                          <strong>{stat.averagePity !== null ? `${stat.averagePity.toFixed(1)} 抽` : "—"}</strong>
                        </div>
                        <div>
                          <span className="muted">四星</span>
                          <strong>{stat.knownRank ? stat.fourStar : "—"}</strong>
                        </div>
                      </div>
                    </div>

                    <div className="gacha-five-stars">
                      <div className="gacha-five-stars-head">
                        <span className="small muted">五星出金记录</span>
                        <span className="small muted tabular">{stat.fiveStars.length} 次</span>
                      </div>
                      {stat.fiveStars.length > 0 ? (
                        <div className="five-star-list">
                          {stat.fiveStars.map((hit, idx) => (
                            <span key={`${stat.pool}-${hit.time}-${hit.name}-${idx}`}
                              className="five-star-chip" data-luck={hitLuck(hit.pity, config)} title={hit.time}>
                              <span>{hit.name}</span>
                              <span className="five-star-pity tabular">{hit.pity} 抽</span>
                            </span>
                          ))}
                        </div>
                      ) : (
                        <p className="small muted gacha-no-five">本池暂未识别到五星记录</p>
                      )}
                    </div>
                  </article>
                );
              })}
            </div>
          ) : (
            <p className="small muted">当前档案暂未生成分池统计，可切换至「抽卡明细」查看记录。</p>
          )}
        </section>
      ) : (
        <div className="panel table-panel">
          <div className="panel-title">
            <h2>{pool ? poolName(archive.game, pool) : "全部卡池明细"}</h2>
            <span className="small muted tabular">{page.total} 条匹配记录</span>
          </div>
          <div className="pool-filter-bar">
            <div className="pill-group" role="group" aria-label="筛选卡池">
              <button type="button" className="pill-button" aria-pressed={pool === ""} onClick={() => { setPool(""); setOffset(0); }}>
                全部卡池 · {archive.total}
              </button>
              {orderedPoolEntries.map(([key, count]) => <button key={key} type="button" className="pill-button"
                aria-pressed={pool === key} onClick={() => { setPool(key); setOffset(0); }}>
                {poolName(archive.game, key)} · {count}
              </button>)}
            </div>
            <div className="pill-group" role="group" aria-label="筛选稀有度">
              <button type="button" className="pill-button" aria-pressed={minRank === null} onClick={() => { setMinRank(null); setOffset(0); }}>全部</button>
              <button type="button" className="pill-button" aria-pressed={minRank === 4} onClick={() => { setMinRank(4); setOffset(0); }}>4★ 及以上</button>
              <button type="button" className="pill-button" aria-pressed={minRank === 5} onClick={() => { setMinRank(5); setOffset(0); }}>仅看 5★</button>
            </div>
          </div>
          <table className="gacha-records-table" aria-busy={pageLoading}>
            <thead><tr><th>物品</th><th>卡池</th><th>稀有度</th><th>时间</th></tr></thead>
            <tbody>{pageLoading ? [0, 1, 2, 3].map(row => <tr key={row} aria-hidden="true">
              <td colSpan={4}><div className="skeleton-shimmer skeleton-line" /></td>
            </tr>) :
              page.rows.length ? page.rows.map(row => {
                const rowConfig = getPoolConfig(archive.game, row.pool);
                return <tr key={row.id} data-rank={row.rank ?? 0}>
                  <td><strong className={row.rank === 5 ? "gold" : undefined}>{row.name}</strong></td>
                  <td><span className="subcat-tag" data-tone={rowConfig.tone}>{rowConfig.name}</span></td>
                  <td><span className={"rarity-pill rank-" + (row.rank ?? 0)}>{row.rank ? `${row.rank}★` : "—"}</span></td>
                  <td className="mono">{row.time}</td>
                </tr>;
              }) : <tr><td colSpan={4} className="muted">当前筛选下没有记录</td></tr>}</tbody>
          </table>
          <div className="pagination">
            <span className="small muted tabular">{page.total ? (offset + 1) + "–" + Math.min(offset + pageSize, page.total) + " / " + page.total : "0 条"}</span>
            <button className="icon-button" aria-label="上一页" disabled={!offset || pageLoading} onClick={() => setOffset(offset - pageSize)}><ChevronLeft size={18} /></button>
            <button className="icon-button" aria-label="下一页" disabled={offset + pageSize >= page.total || pageLoading} onClick={() => setOffset(offset + pageSize)}><ChevronRight size={18} /></button>
          </div>
        </div>
      )
    ) : <EmptyState icon={<Sparkles size={29} />}
      title={loading ? "正在读取记录" : syncing ? "正在同步抽卡记录" : shown ? "该账号还没有抽卡记录" : "还没有抽卡记录"}
      detail={loading || syncing ? undefined : syncStarrail
        ? "在崩铁 PC 客户端打开对应账号的跃迁历史并等列表加载，然后点「同步跃迁」。"
        : syncAccount
        ? "可同步米游社授权的祈愿历史，也可导入 UIGF 档案。"
        : "选择原神 UIGF 或崩铁 UIGF／SRGF 的 JSON 导出文件。"} />}
  </>;
}
