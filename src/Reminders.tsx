import { invoke } from "@tauri-apps/api/core";
import { Bell, CalendarDays, Clock, RefreshCw, Sparkles } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { EmptyState, GameMark } from "./Accounts";
import { ActivityCalendar } from "./ActivityCalendar";
import { errorMessage, games, type Game } from "./model";
import { createProgressChannel, formatProgressLabel, InlineProgress, type Progress } from "./progress";
import {
  classifyReminder,
  day,
  deadlineFormat,
  kindNames,
  type Kind,
  type Reminder,
  type ReminderEntry,
  type SubCategory,
} from "./reminderSchedule";

const cacheKey = "game-daily-hub-reminders-v2";

type ViewMode = "games" | "timeline" | "calendar";
type UrgencyTone = "warning" | "soon" | "neutral";

interface VersionChange {
  title: string;
  at: number;
  announced: boolean;
}

interface Feed {
  game: Game;
  kind: Kind;
  entries: Reminder[];
  error: string | null;
  version?: { change: VersionChange | null; error?: string | null };
}

interface Schedule {
  feeds: Feed[];
  checkedAt: number | null;
}

function readCache(): Schedule {
  try {
    const cached = JSON.parse(localStorage.getItem(cacheKey) ?? "null") as Schedule | null;
    if (cached && Array.isArray(cached.feeds)) return cached;
  } catch {
    // A fresh sync also works when local browser storage is unavailable.
  }
  return { feeds: [], checkedAt: null };
}

function mergeSchedules(previous: Feed[], incoming: Feed[], now: number): Feed[] {
  return incoming.map(feed => {
    const old = previous.find(candidate => candidate.game === feed.game && candidate.kind === feed.kind);
    if (!old) return feed;
    const cached = old.version?.change;
    const merged = feed.version?.error && !feed.version.change && cached && cached.at > now
      ? { ...feed, version: { ...feed.version, change: cached } } : feed;
    if (!feed.error && feed.game !== "reverse1999") return merged;
    const updatedTitles = new Set(feed.entries.map(entry => entry.title));
    const remembered = old.entries.filter(entry => entry.endAt > now && !updatedTitles.has(entry.title));
    return { ...merged, entries: [...feed.entries, ...remembered] };
  });
}

export function useReminders() {
  const [schedule, setSchedule] = useState(readCache);
  const [now, setNow] = useState(() => Date.now() / 1000);
  const [loading, setLoading] = useState(true);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [error, setError] = useState("");
  const refreshing = useRef(false);

  async function refresh() {
    if (refreshing.current) return;
    refreshing.current = true;
    setLoading(true);
    setProgress(null);
    setError("");
    try {
      const onProgress = createProgressChannel(setProgress);
      const incoming = await invoke<Feed[]>("fetch_reminders", { onProgress });
      const checkedAt = Date.now() / 1000;
      setNow(checkedAt);
      setSchedule(previous => ({ feeds: mergeSchedules(previous.feeds, incoming, checkedAt), checkedAt }));
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setLoading(false);
      setProgress(null);
      refreshing.current = false;
    }
  }

  useEffect(() => {
    void refresh();
    const clock = window.setInterval(() => setNow(Date.now() / 1000), 30_000);
    const update = window.setInterval(() => void refresh(), 4 * 60 * 60_000);
    return () => {
      window.clearInterval(clock);
      window.clearInterval(update);
    };
  }, []);

  useEffect(() => {
    try { localStorage.setItem(cacheKey, JSON.stringify(schedule)); } catch { /* cache is optional */ }
  }, [schedule]);

  const entries: ReminderEntry[] = schedule.feeds.flatMap(({ game, kind, entries }) =>
    entries.filter(entry => entry.endAt > now).map(entry => ({ ...entry, game, kind }))
  ).sort((a, b) => a.endAt - b.endAt);
  const expiring = entries.filter(entry => entry.endAt - now <= day && (entry.startAt ?? now) <= now);
  return { entries, expiring, feeds: schedule.feeds, checkedAt: schedule.checkedAt, now, loading, progress, error, refresh };
}

type Reminders = ReturnType<typeof useReminders>;

function remaining(seconds: number) {
  const minutes = Math.ceil(seconds / 60);
  if (seconds > day) {
    return `剩 ${Math.floor(minutes / (24 * 60))} 天 ${Math.floor((minutes % (24 * 60)) / 60)} 小时`;
  }
  if (minutes >= 60) return `剩 ${Math.floor(minutes / 60)} 小时 ${minutes % 60} 分`;
  return `剩 ${minutes} 分钟`;
}

function deadlineMeta(entry: ReminderEntry, now: number): { active: boolean; urgent: boolean; tone: UrgencyTone; status: string } {
  const active = (entry.startAt ?? now) <= now;
  if (!active) {
    return {
      active: false,
      urgent: false,
      tone: "neutral",
      status: `${deadlineFormat.format((entry.startAt ?? now) * 1000)} 开启`,
    };
  }
  const left = entry.endAt - now;
  const urgent = left <= day;
  const tone: UrgencyTone = urgent ? "warning" : left <= 3 * day ? "soon" : "neutral";
  return { active: true, urgent, tone, status: remaining(left) };
}

export function ReminderNotice({ entries, open }: { entries: ReminderEntry[]; open: () => void }) {
  if (!entries.length) return null;
  return <div className="notice reminder-notice" role="status">
    <Bell size={17} aria-hidden="true" />
    <div>
      <strong>{entries.length} 项活动或卡池将在 24 小时内结束</strong>
      <p className="small">{entries.slice(0, 2).map(entry => entry.title).join("、")}{entries.length > 2 ? " 等" : ""}</p>
    </div>
    <button className="text-button" type="button" onClick={open}>查看</button>
  </div>;
}

export function RemindersPage({ data }: { data: Reminders }) {
  const [game, setGame] = useState<Game | "all">("all");
  const [kind, setKind] = useState<Kind | "all">("all");
  const [viewMode, setViewMode] = useState<ViewMode>("games");
  const { entries, feeds, checkedAt, now, loading, progress, error, refresh } = data;
  const matches = (entry: { game: Game; kind: Kind }) =>
    (game === "all" || entry.game === game) && (kind === "all" || entry.kind === kind);
  const filtered = entries.filter(matches);
  const unavailable = feeds.filter(feed => feed.error && matches(feed));
  const urgentEntries = filtered.filter(entry => (entry.startAt ?? now) <= now && entry.endAt - now <= day);

  return <>
    <header className="page-header">
      <div>
        <h1>{viewMode === "calendar" ? "活动日历" : "到期提醒"}</h1>
        <p className="muted">国服 · 北京时间{checkedAt ? ` · ${deadlineFormat.format(checkedAt * 1000)} 检查` : ""}</p>
      </div>
      <button type="button" className="button secondary tabular" onClick={() => void refresh()} disabled={loading}>
        <RefreshCw size={17} className={loading ? "spin" : undefined} />
        {loading ? formatProgressLabel(progress, "刷新中…", "刷新中") : "刷新日程"}
      </button>
    </header>
    {loading && <InlineProgress progress={progress} fallback="正在连接日程来源…" />}
    <div className="reminder-filters">
      <div className="pill-group" role="group" aria-label="筛选提醒游戏">
        <button type="button" className="pill-button" aria-pressed={game === "all"} onClick={() => setGame("all")}>全部</button>
        {Object.entries(games).map(([key, info]) => <button key={key} type="button" className="pill-button"
          aria-pressed={game === key} onClick={() => setGame(key as Game)}>{info.name}</button>)}
      </div>
      <select aria-label="筛选提醒类型" value={kind} onChange={event => setKind(event.target.value as Kind | "all")}>
        <option value="all">活动和卡池</option>
        <option value="activity">只看活动</option>
        <option value="pool">只看卡池</option>
      </select>
      <div className="segments reminder-modes" role="group" aria-label="日程视图">
        <button type="button" aria-pressed={viewMode === "games"} onClick={() => setViewMode("games")}>按游戏</button>
        <button type="button" aria-pressed={viewMode === "timeline"} onClick={() => setViewMode("timeline")}>按时间</button>
        <button type="button" aria-pressed={viewMode === "calendar"} onClick={() => setViewMode("calendar")}>月历</button>
      </div>
    </div>
    {error && <p className="notice error" role="alert">{error}</p>}

    {viewMode === "games" && <>
      {urgentEntries.length > 0 && <UrgentStrip entries={urgentEntries} now={now} />}
      <GameBoards feeds={feeds} entries={filtered} game={game} kind={kind} now={now} />
    </>}

    {viewMode === "timeline" && <>
      <VersionCountdown feeds={feeds} game={game} now={now} />
      {unavailable.length > 0 && <div className="notice warning" role="status">
        {unavailable.map(feed => <p key={feed.game + feed.kind}>
          {games[feed.game].name} · {kindNames[feed.kind]} · {feed.error}{feed.entries.length > 0 ? " 仍显示已有日程。" : ""}
        </p>)}
      </div>}
      <TimelineBuckets entries={filtered} now={now} loading={loading} hasErrors={Boolean(unavailable.length || error)} />
    </>}

    {viewMode === "calendar" && <>
      {unavailable.length > 0 && <div className="notice warning" role="status">
        {unavailable.map(feed => <p key={feed.game + feed.kind}>
          {games[feed.game].name} · {kindNames[feed.kind]} · {feed.error}{feed.entries.length > 0 ? " 仍显示已有日程。" : ""}
        </p>)}
      </div>}
      <ActivityCalendar entries={filtered} now={now}
        emptyMessage={loading ? "正在读取日程" : unavailable.length || error ? "暂时无法确认当日日程" : "当天暂无已收录日程"} />
    </>}
  </>;
}

function UrgentStrip({ entries, now }: { entries: ReminderEntry[]; now: number }) {
  return <section className="reminder-urgent-box" aria-label="24 小时内到期">
    <div className="reminder-urgent-head">
      <div className="reminder-urgent-title">
        <Clock size={15} aria-hidden="true" />
        <h2>即将到期 · 24 小时内</h2>
      </div>
      <span className="small tabular">{entries.length} 项</span>
    </div>
    <div className="reminder-urgent-grid">
      {entries.map(entry => {
        const sub = classifyReminder(entry);
        return (
          <div className="reminder-urgent-item" data-tone={sub.tone} key={`${entry.game}-${entry.kind}-${entry.title}-${entry.endAt}`}>
            <GameMark game={entry.game} />
            <div className="reminder-urgent-info">
              <div className="reminder-item-top">
                <span className="subcat-tag" data-tone={sub.tone}>{sub.label}</span>
                <strong title={entry.title}>{entry.title}</strong>
              </div>
              {entry.detail && <p className="small reminder-detail">{entry.detail}</p>}
            </div>
            <div className="reminder-time">
              <span className="status-pill warning">{remaining(entry.endAt - now)}</span>
              <p className="small muted mono">{deadlineFormat.format(entry.endAt * 1000)} 截止</p>
            </div>
          </div>
        );
      })}
    </div>
  </section>;
}

function GameBoards({
  feeds,
  entries,
  game,
  kind,
  now,
}: {
  feeds: Feed[];
  entries: ReminderEntry[];
  game: Game | "all";
  kind: Kind | "all";
  now: number;
}) {
  const listedGames = game === "all" ? (Object.keys(games) as Game[]) : [game];
  const showPools = kind !== "activity";
  const showActivities = kind !== "pool";

  return <div className="reminder-boards">
    {listedGames.map(currentGame => {
      const gameEntries = entries.filter(entry => entry.game === currentGame);
      const pools = gameEntries.filter(entry => entry.kind === "pool");
      const activities = gameEntries.filter(entry => entry.kind === "activity");
      const gameErrors = feeds.filter(feed =>
        feed.game === currentGame && feed.error && (kind === "all" || feed.kind === kind),
      );
      const versionSchedule = feeds.find(feed => feed.game === currentGame && feed.kind === "activity")?.version;
      const versionChange = versionSchedule?.change && versionSchedule.change.at > now ? versionSchedule.change : null;
      const versionError = versionSchedule?.error;

      const countSummary = [
        showPools ? `${pools.length} 项卡池` : null,
        showActivities ? `${activities.length} 项活动` : null,
      ].filter(Boolean).join(" · ");

      return <section className="panel reminder-game-board" data-game={currentGame} key={currentGame}
        aria-label={`${games[currentGame].name} 日程`}>
        <header className="reminder-board-head">
          <div className="reminder-board-identity">
            <GameMark game={currentGame} />
            <div>
              <h2>{games[currentGame].name}</h2>
              <p className="small muted tabular">{countSummary}</p>
            </div>
          </div>
          <div className="reminder-version-badge" title={versionError ?? versionChange?.title ?? undefined}>
            {versionChange ? <>
              <span className="reminder-version-title">
                {versionChange.title}{versionError ? " · 上次" : ""}
              </span>
              <span className={"status-pill " + (versionChange.at - now <= day ? "warning" : "neutral")}>
                {remaining(versionChange.at - now)}
              </span>
              <span className="small muted mono">
                {deadlineFormat.format(versionChange.at * 1000)} {versionChange.announced ? "维护" : "预计"}
              </span>
            </> : versionError ? <>
              <span className="status-pill warning">版本获取失败</span>
              <span className="small muted reminder-version-err">{versionError}</span>
            </> : (
              <span className="small muted">下一版本日期暂未公布</span>
            )}
          </div>
        </header>

        {gameErrors.length > 0 && <div className="reminder-board-warning" role="status">
          {gameErrors.map(feed => <p key={feed.kind} className="small">
            {kindNames[feed.kind]} · {feed.error}{feed.entries.length > 0 ? " 仍显示已有日程。" : ""}
          </p>)}
        </div>}

        <div className="reminder-board-columns" data-single={kind !== "all" || undefined}>
          {showPools && (
            <ReminderColumn
              title="当期卡池"
              columnKind="pool"
              icon={<Sparkles size={14} aria-hidden="true" />}
              entries={pools}
              emptyText="暂无当期卡池"
              now={now}
            />
          )}
          {showActivities && (
            <ReminderColumn
              title="限时活动"
              columnKind="activity"
              icon={<CalendarDays size={14} aria-hidden="true" />}
              entries={activities}
              emptyText="暂无限时活动"
              now={now}
            />
          )}
        </div>
      </section>;
    })}
  </div>;
}

function groupBySubCategory(entries: ReminderEntry[]): { sub: SubCategory; items: ReminderEntry[] }[] {
  const map = new Map<string, { sub: SubCategory; items: ReminderEntry[] }>();
  for (const entry of entries) {
    const sub = classifyReminder(entry);
    const existing = map.get(sub.key);
    if (existing) existing.items.push(entry);
    else map.set(sub.key, { sub, items: [entry] });
  }
  return [...map.values()].sort((left, right) => left.sub.order - right.sub.order);
}

function ReminderColumn({
  title,
  columnKind,
  icon,
  entries,
  emptyText,
  now,
}: {
  title: string;
  columnKind: Kind;
  icon: ReactNode;
  entries: ReminderEntry[];
  emptyText: string;
  now: number;
}) {
  const groups = groupBySubCategory(entries);
  return <div className="reminder-column">
    <div className="reminder-column-head" data-column-kind={columnKind}>
      <span className="reminder-column-title">{icon}<h3>{title}</h3></span>
      <span className="small muted tabular">{entries.length}</span>
    </div>
    {groups.length > 0 ? (
      <div className="reminder-subgroups">
        {groups.map(({ sub, items }) => (
          <div className="reminder-subgroup" key={sub.key}>
            <div className="reminder-subgroup-head" data-tone={sub.tone}>
              <span className="subcat-tag" data-tone={sub.tone}>{sub.label}</span>
              <span className="small muted tabular">{items.length} 项</span>
            </div>
            <ul className="reminder-column-list">
              {items.map(entry => {
                const { active, urgent, tone, status } = deadlineMeta(entry, now);
                return <li className="reminder-item" data-tone={sub.tone} key={`${entry.game}-${entry.kind}-${entry.title}-${entry.endAt}`}
                  data-urgent={urgent || undefined}>
                  <div className="reminder-item-main">
                    <div className="reminder-item-top">
                      <strong>{entry.title}</strong>
                      {!active && <span className="reminder-kind-tag" data-kind="upcoming">即将开启</span>}
                    </div>
                    {entry.detail && <p className="small reminder-detail">{entry.detail}</p>}
                    <p className="small muted mono reminder-item-deadline">
                      {deadlineFormat.format(entry.endAt * 1000)} 截止
                    </p>
                  </div>
                  <div className="reminder-item-aside">
                    <span className={"status-pill " + tone}>{status}</span>
                  </div>
                </li>;
              })}
            </ul>
          </div>
        ))}
      </div>
    ) : (
      <p className="small muted reminder-column-empty">{emptyText}</p>
    )}
  </div>;
}

function VersionCountdown({ feeds, game, now }: { feeds: Feed[]; game: Game | "all"; now: number }) {
  const listedGames = game === "all" ? Object.keys(games) as Game[] : [game];
  const rows = listedGames.map(game => {
    const schedule = feeds.find(feed => feed.game === game && feed.kind === "activity")?.version;
    const change = schedule?.change;
    return { game, error: schedule?.error, change: change && change.at > now ? change : null };
  }).sort((a, b) => (a.change?.at ?? Infinity) - (b.change?.at ?? Infinity));

  return <section aria-label="下一版本倒计时" className="version-grid">
    {rows.map(({ game, error, change }) => <article className="panel version-card" data-game={game} key={game}>
      <div className="version-card-head">
        <GameMark game={game} />
        <div>
          <strong>{games[game].name}</strong>
          <p className="small muted" title={change?.title}>{change ? `${change.title}${error ? " · 上次日程" : ""}` : "下一版本"}</p>
        </div>
      </div>
      <div className="version-card-foot">
        <span className={"status-pill " + (change && change.at - now <= day ? "warning" : "neutral")} title={error ?? undefined}>
          {change ? remaining(change.at - now) : error ? "获取失败" : "暂无明确日期"}
        </span>
        {change && <span className="small muted mono">
          {deadlineFormat.format(change.at * 1000)} {change.announced ? "维护" : "预计"}
        </span>}
      </div>
      {error && <p className="small muted version-card-error" title={error}>{error}</p>}
    </article>)}
  </section>;
}

function TimelineBuckets({
  entries,
  now,
  loading,
  hasErrors,
}: {
  entries: ReminderEntry[];
  now: number;
  loading: boolean;
  hasErrors: boolean;
}) {
  if (!entries.length) {
    return <EmptyState icon={<CalendarDays size={27} />}
      title={loading ? "正在读取日程" : hasErrors ? "暂时无法确认日程" : "暂无已收录日程"} />;
  }

  const urgent = entries.filter(entry => (entry.startAt ?? now) <= now && entry.endAt - now <= day);
  const week = entries.filter(entry => (entry.startAt ?? now) <= now && entry.endAt - now > day && entry.endAt - now <= 7 * day);
  const later = entries.filter(entry => (entry.startAt ?? now) <= now && entry.endAt - now > 7 * day);
  const upcoming = entries.filter(entry => (entry.startAt ?? now) > now);

  const buckets = [
    { id: "urgent", title: "24 小时内到期", entries: urgent },
    { id: "week", title: "7 天内到期", entries: week },
    { id: "later", title: "7 天后到期", entries: later },
    { id: "upcoming", title: "即将开启", entries: upcoming },
  ].filter(bucket => bucket.entries.length > 0);

  return <div className="reminder-timeline-groups">
    {buckets.map(bucket => (
      <section className="launch-group-box reminder-bucket-box" key={bucket.id} aria-labelledby={`bucket-${bucket.id}`}>
        <div className="launch-group-header">
          <h2 id={`bucket-${bucket.id}`}>{bucket.title}</h2>
          <span className="small muted tabular">{bucket.entries.length} 项</span>
        </div>
        <div className="panel reminder-list">
          <ul>
            {bucket.entries.map(entry => {
              const { urgent: isUrgent, tone, status } = deadlineMeta(entry, now);
              const sub = classifyReminder(entry);
              return <li key={`${entry.game}-${entry.kind}-${entry.title}-${entry.endAt}`} data-urgent={isUrgent || undefined}>
                <GameMark game={entry.game} />
                <div className="reminder-entry">
                  <div className="reminder-item-top">
                    <span className="subcat-tag" data-tone={sub.tone}>{sub.label}</span>
                    <strong>{entry.title}</strong>
                  </div>
                  {entry.detail && <p className="small reminder-detail">{entry.detail}</p>}
                  <p className="small muted">{games[entry.game].name}</p>
                </div>
                <div className="reminder-time">
                  <span className={"status-pill " + tone}>{status}</span>
                  <p className="small muted mono">{deadlineFormat.format(entry.endAt * 1000)} 截止</p>
                </div>
              </li>;
            })}
          </ul>
        </div>
      </section>
    ))}
  </div>;
}
