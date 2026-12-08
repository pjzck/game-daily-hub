import { invoke } from "@tauri-apps/api/core";
import { ChevronRight, Pencil, Plus, ReceiptText, Trash2 } from "lucide-react";
import { useEffect, useState, type FormEvent } from "react";
import { EmptyState, Modal } from "./Accounts";
import { errorMessage, games } from "./model";

interface Entry {
  id: string;
  game: string;
  date: string;
  title: string;
  amountCents: number;
  note: string;
}

type Mode = "day" | "month";
interface Group {
  period: string;
  total: bigint;
  entries: Entry[];
}

const wholeYuan = new Intl.NumberFormat("zh-CN");
const knownGames: string[] = Object.values(games).map(game => game.name);

function localToday() {
  const now = new Date();
  const month = String(now.getMonth() + 1).padStart(2, "0");
  const day = String(now.getDate()).padStart(2, "0");
  return `${now.getFullYear()}-${month}-${day}`;
}

function decimalAmount(cents: bigint) {
  return String(cents % 100n).padStart(2, "0");
}

function money(cents: bigint) {
  return `¥${wholeYuan.format(cents / 100n)}.${decimalAmount(cents)}`;
}

function periodLabel(period: string) {
  const [year, month, day] = period.split("-");
  return `${year}年${Number(month)}月${day ? `${Number(day)}日` : ""}`;
}

export function Ledger() {
  const [entries, setEntries] = useState<Entry[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [game, setGame] = useState("");
  const [mode, setMode] = useState<Mode>("month");
  const [month, setMonth] = useState(() => localToday().slice(0, 7));
  const [period, setPeriod] = useState("");
  const [editing, setEditing] = useState<Entry | null>();
  const [deleting, setDeleting] = useState<Entry>();
  const year = month.slice(0, 4);
  const gameChoices = [...new Set([...knownGames, ...entries.map(entry => entry.game)])]
    .sort((left, right) => left.localeCompare(right, "zh-CN"));
  const years = [...new Set([year, localToday().slice(0, 4), ...entries.map(entry => entry.date.slice(0, 4))])]
    .sort().reverse();
  const scope = mode === "day" ? month : year;
  const filtered = entries.filter(entry => (!game || entry.game === game) && entry.date.startsWith(scope))
    .sort((left, right) => right.date.localeCompare(left.date));
  const grouped = new Map<string, Group>();
  let total = 0n;
  for (const entry of filtered) {
    const key = mode === "day" ? entry.date : entry.date.slice(0, 7);
    const group = grouped.get(key) ?? { period: key, total: 0n, entries: [] };
    const amount = BigInt(entry.amountCents);
    group.entries.push(entry);
    group.total += amount;
    grouped.set(key, group);
    total += amount;
  }
  const groups = [...grouped.values()];
  const maxGroupTotal = groups.reduce((max, group) => group.total > max ? group.total : max, 0n);
  const selected = grouped.get(period) ?? groups[0];

  async function load() {
    setError("");
    setLoading(true);
    try {
      const rows = await invoke<Entry[]>("list_ledger_entries");
      const currentYear = localToday().slice(0, 4);
      if (rows.length > 0 && !rows.some(row => row.date.startsWith(currentYear))) {
        setMonth(rows[0].date.slice(0, 7));
      }
      setEntries(rows);
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => { void load(); }, []);

  function changeMode(next: Mode) {
    if (next === mode) return;
    if (selected) setMonth(selected.period.slice(0, 7));
    setMode(next);
    setPeriod("");
  }

  function saved(entry: Entry) {
    setEntries(current => editing
      ? current.map(row => row.id === entry.id ? entry : row)
      : [entry, ...current]);
    if (game && game !== entry.game) setGame(entry.game);
    setMonth(entry.date.slice(0, 7));
    setPeriod(mode === "day" ? entry.date : entry.date.slice(0, 7));
    setEditing(undefined);
  }

  return <>
    <header className="page-header">
      <h1>游戏记账本</h1>
      <button className="button primary" disabled={loading || !!error} onClick={() => setEditing(null)}>
        <Plus size={18} aria-hidden="true" />记一笔
      </button>
    </header>
    {loading ? <p className="notice" role="status">正在读取支出记录…</p> : error ?
      <div className="notice error" role="alert">{error}<button className="text-button" onClick={load}>重新读取</button></div> : <>
      <section className="panel ledger-controls" aria-label="支出筛选与合计">
        <div className="ledger-total" aria-live="polite">
          <span className="muted small">{mode === "day" ? "所选月份支出" : "所选年份支出"}</span>
          <strong>{money(total)}</strong>
          <span className="muted small">{filtered.length} 笔</span>
        </div>
        <div className="ledger-filters">
          <label>游戏<select aria-label="游戏" value={game} onChange={event => { setGame(event.target.value); setPeriod(""); }}>
            <option value="">全部游戏</option>
            {gameChoices.map(name => <option key={name} value={name}>{name}</option>)}
          </select></label>
          {mode === "month" ? <label>年份<select aria-label="年份" value={year} onChange={event => {
            setMonth(event.target.value + month.slice(4));
            setPeriod("");
          }}>
            {years.map(value => <option key={value} value={value}>{value} 年</option>)}
          </select></label> : <label>月份<input type="month" min="0001-01" max="9999-12" value={month}
            onChange={event => {
              if (!/^\d{4}-(0[1-9]|1[0-2])$/.test(event.target.value) || event.target.value.startsWith("0000")) return;
              setMonth(event.target.value);
              setPeriod("");
            }} /></label>}
          <div className="segments ledger-segments" role="group" aria-label="汇总方式">
            <button type="button" aria-pressed={mode === "day"} onClick={() => changeMode("day")}>按日</button>
            <button type="button" aria-pressed={mode === "month"} onClick={() => changeMode("month")}>按月</button>
          </div>
        </div>
      </section>
      {selected ? <div className="ledger-content">
        <section className="panel ledger-groups" aria-labelledby="ledger-summary-heading">
          <div className="panel-title"><h2 id="ledger-summary-heading">{mode === "day" ? "每日汇总" : "每月汇总"}</h2></div>
          <ul className="ledger-periods">
            {groups.map(group => {
              const pct = maxGroupTotal > 0n ? Number((group.total * 100n) / maxGroupTotal) : 0;
              return <li key={group.period}>
                <button type="button" className="ledger-period" aria-pressed={selected.period === group.period}
                  onClick={() => setPeriod(group.period)}>
                  <div className="ledger-period-row">
                    <span><strong>{periodLabel(group.period)}</strong><small>{group.entries.length} 笔</small></span>
                    <span className="ledger-period-amount">{money(group.total)}<ChevronRight size={15} aria-hidden="true" /></span>
                  </div>
                  <div className="period-bar-track" aria-hidden="true">
                    <div className="period-bar-fill" style={{ width: `${Math.max(4, pct)}%` }} />
                  </div>
                </button>
              </li>;
            })}
          </ul>
        </section>
        <section className="panel table-panel ledger-details" aria-labelledby="ledger-detail-heading">
          <div className="panel-title">
            <h2 id="ledger-detail-heading">支出明细</h2>
            <span className="muted small">{periodLabel(selected.period)}</span>
          </div>
          <div className="ledger-table-scroll">
            <table aria-labelledby="ledger-detail-heading">
              <thead><tr><th scope="col">日期</th><th scope="col">游戏与项目</th><th scope="col" className="ledger-amount">金额</th><th scope="col">操作</th></tr></thead>
              <tbody>{selected.entries.map(entry => <tr key={entry.id}>
                <td className="ledger-date"><time dateTime={entry.date}>{entry.date}</time></td>
                <td className="ledger-item"><span className="game-tag">{entry.game}</span><strong>{entry.title}</strong>
                  {entry.note && <p className="muted small ledger-note">{entry.note}</p>}
                </td>
                <td className="ledger-amount"><strong>{money(BigInt(entry.amountCents))}</strong></td>
                <td><div className="icon-actions">
                  <button type="button" className="icon-button" aria-label={`编辑 ${entry.title}`} title="编辑" onClick={() => setEditing(entry)}>
                    <Pencil size={16} aria-hidden="true" />
                  </button>
                  <button type="button" className="icon-button delete-button" aria-label={`删除 ${entry.title}`} title="删除" onClick={() => setDeleting(entry)}>
                    <Trash2 size={16} aria-hidden="true" />
                  </button>
                </div></td>
              </tr>)}</tbody>
            </table>
          </div>
        </section>
      </div> : <EmptyState icon={<ReceiptText size={28} aria-hidden="true" />}
        title={entries.length ? "当前筛选下没有支出" : "还没有支出记录"} />}
    </>}
    {editing !== undefined && <EntryDialog entry={editing} games={gameChoices} defaultGame={game}
      close={() => setEditing(undefined)} saved={saved} />}
    {deleting && <DeleteDialog entry={deleting} close={() => setDeleting(undefined)} removed={id => {
      setEntries(current => current.filter(entry => entry.id !== id));
      if (game && !knownGames.includes(game) && !entries.some(entry => entry.id !== id && entry.game === game)) {
        setGame("");
      }
      setDeleting(undefined);
    }} />}
  </>;
}

function EntryDialog({ entry, games, defaultGame, close, saved }: {
  entry: Entry | null;
  games: string[];
  defaultGame: string;
  close: () => void;
  saved: (entry: Entry) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const cents = BigInt(entry?.amountCents ?? 0);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const input = Object.fromEntries(new FormData(event.currentTarget));
    setError("");
    setBusy(true);
    try {
      saved(await invoke<Entry>("save_ledger_entry", { id: entry?.id ?? null, input }));
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setBusy(false);
    }
  }

  return <Modal title={entry ? "编辑支出" : "记一笔支出"} busy={busy} close={close}>
    <form onSubmit={submit}>
      <fieldset disabled={busy}>
        <label>游戏<input name="game" list="ledger-game-choices" placeholder="选择或输入游戏名" required maxLength={80}
          defaultValue={entry?.game ?? defaultGame} /></label>
        <datalist id="ledger-game-choices">{games.map(game => <option key={game} value={game} />)}</datalist>
        <label>项目<input name="title" placeholder="例如月卡、战令" required maxLength={120} defaultValue={entry?.title} /></label>
        <div className="field-grid">
          <label>日期<input name="date" type="date" min="0001-01-01" max="9999-12-31" required defaultValue={entry?.date ?? localToday()} /></label>
          <label>金额（人民币）<input name="amount" inputMode="decimal" required maxLength={20} placeholder="0.00"
            defaultValue={entry ? `${cents / 100n}.${decimalAmount(cents)}` : ""} /></label>
        </div>
        <label>备注<span>可选</span><textarea className="memo-input" name="note" rows={3} maxLength={500} defaultValue={entry?.note} /></label>
      </fieldset>
      {error && <p className="notice error" role="alert">{error}</p>}
      <div className="dialog-actions">
        <button type="button" className="button secondary" onClick={close} disabled={busy}>取消</button>
        <button type="submit" className="button primary" disabled={busy}>{busy ? "保存中…" : "保存支出"}</button>
      </div>
    </form>
  </Modal>;
}

function DeleteDialog({ entry, close, removed }: { entry: Entry; close: () => void; removed: (id: string) => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  async function remove() {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      await invoke("delete_ledger_entry", { id: entry.id });
      removed(entry.id);
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setBusy(false);
    }
  }

  return <Modal title="删除支出" busy={busy} close={close}>
    <p className="form-description">删除 {entry.date}「{entry.game}」的「{entry.title}」支出 {money(BigInt(entry.amountCents))}？</p>
    {error && <p className="notice error" role="alert">{error}</p>}
    <div className="dialog-actions">
      <button type="button" className="button secondary" onClick={close} disabled={busy}>取消</button>
      <button type="button" className="button danger" onClick={() => void remove()} disabled={busy}>{busy ? "删除中…" : "删除支出"}</button>
    </div>
  </Modal>;
}
