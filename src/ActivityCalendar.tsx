import { ChevronLeft, ChevronRight } from "lucide-react";
import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { games } from "./model";
import { day, deadlineFormat, kindNames, type ReminderEntry } from "./reminderSchedule";

const weekdays = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];
const dateFormat = new Intl.DateTimeFormat("zh-CN", { month: "long", day: "numeric", weekday: "short", timeZone: "UTC" });
const dateLabelFormat = new Intl.DateTimeFormat("zh-CN", { year: "numeric", month: "long", day: "numeric", timeZone: "UTC" });
const keyOffsets: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -7, ArrowDown: 7 };
const phases = {
  single: { priority: 0, marker: "开止", title: "当日开启并截止" },
  end: { priority: 1, marker: "止", title: "当日截止" },
  start: { priority: 2, marker: "开", title: "当日开启" },
  ongoing: { priority: 3, marker: "", title: "跨日持续" },
};
type Phase = keyof typeof phases;
interface CalendarEntry extends ReminderEntry {
  firstDay: number | null;
  lastDay: number;
}

function beijingDay(timestamp: number) {
  return Math.floor((timestamp + 8 * 3600) / day);
}

function civilDate(date: number) {
  return new Date(date * day * 1000);
}

function monthStart(year: number, month: number) {
  return Date.UTC(year, month, 1) / (day * 1000);
}

function eventKey(entry: ReminderEntry) {
  return JSON.stringify([entry.game, entry.kind, entry.title, entry.endAt]);
}

function eventsOn(date: number, entries: CalendarEntry[]) {
  return entries.filter(({ firstDay, lastDay }) => date <= lastDay && date >= (firstDay ?? lastDay))
    .map(entry => {
      const phase: Phase = date === entry.lastDay ? (date === entry.firstDay ? "single" : "end")
        : date === entry.firstDay ? "start" : "ongoing";
      return { entry, phase };
    })
    .sort((left, right) => phases[left.phase].priority - phases[right.phase].priority
      || left.entry.endAt - right.entry.endAt);
}

export function ActivityCalendar({ entries, now, emptyMessage }: {
  entries: ReminderEntry[];
  now: number;
  emptyMessage: string;
}) {
  const [chosenDay, setChosenDay] = useState<number | null>(null);
  const calendarDays = useRef<HTMLDivElement>(null);
  const moveFocus = useRef(false);
  const today = beijingDay(now);
  const selectedDay = chosenDay ?? today;
  const selectedDate = civilDate(selectedDay);
  const year = selectedDate.getUTCFullYear();
  const month = selectedDate.getUTCMonth();
  const start = monthStart(year, month);
  const end = monthStart(year, month + 1);
  const leftPadding = (civilDate(start).getUTCDay() + 6) % 7;
  const weeks = Math.ceil((leftPadding + end - start) / 7);
  const scheduled: CalendarEntry[] = entries.map(entry => ({
    ...entry, firstDay: entry.startAt == null ? null : beijingDay(entry.startAt), lastDay: beijingDay(entry.endAt),
  }));
  const selectedEvents = eventsOn(selectedDay, scheduled);

  useEffect(() => {
    if (!moveFocus.current) return;
    moveFocus.current = false;
    calendarDays.current?.querySelector<HTMLButtonElement>('[aria-pressed="true"]')?.focus();
  }, [selectedDay]);

  function navigateDay(event: KeyboardEvent<HTMLButtonElement>, date: number) {
    const offset = keyOffsets[event.key];
    if (!offset) return;
    event.preventDefault();
    moveFocus.current = true;
    setChosenDay(date + offset);
  }

  return <div className="activity-layout">
    <section className="panel activity-calendar" aria-labelledby="activity-month">
      <div className="panel-title activity-calendar-header">
        <h2 id="activity-month" aria-live="polite">{year}年{month + 1}月</h2>
        <div className="activity-month-actions">
          <button className="icon-button" type="button" aria-label="上个月" title="上个月"
            onClick={() => setChosenDay(monthStart(year, month - 1))}><ChevronLeft size={18} aria-hidden="true" /></button>
          <button className="button secondary activity-today" type="button" onClick={() => setChosenDay(null)}>今天</button>
          <button className="icon-button" type="button" aria-label="下个月" title="下个月"
            onClick={() => setChosenDay(end)}><ChevronRight size={18} aria-hidden="true" /></button>
        </div>
      </div>
      <div className="activity-weekdays" aria-hidden="true">{weekdays.map(label => <span key={label}>{label}</span>)}</div>
      <div className="activity-days" ref={calendarDays}>
        {Array.from({ length: weeks * 7 }, (_, index) => {
          const date = start - leftPadding + index;
          const events = eventsOn(date, scheduled);
          const civil = civilDate(date);
          const selected = selectedDay === date;
          return <button className="activity-date" type="button" key={date}
            aria-label={`${dateLabelFormat.format(civil)}，${events.length} 项日程`} aria-pressed={selected}
            aria-current={date === today ? "date" : undefined} aria-controls="activity-agenda"
            data-outside={date < start || date >= end || undefined} tabIndex={selected ? 0 : -1}
            onClick={() => setChosenDay(date)} onKeyDown={event => navigateDay(event, date)}>
            <span className="activity-day-number">{civil.getUTCDate()}</span>
            {events.slice(0, 2).map(({ entry, phase }) => <span key={eventKey(entry)} className="activity-chip"
              data-game={entry.game} title={`${games[entry.game].name} · ${entry.title} · ${phases[phase].title}`}>
              {phases[phase].marker && <span className="activity-marker">{phases[phase].marker}</span>}
              <span className="activity-chip-title">{entry.title}</span>
            </span>)}
            {events.length > 2 && <span className="activity-overflow">另有 {events.length - 2} 项</span>}
          </button>;
        })}
      </div>
    </section>
    <section className="panel activity-agenda" id="activity-agenda" aria-labelledby="activity-agenda-heading">
      <div className="panel-title">
        <h2 id="activity-agenda-heading">{dateFormat.format(selectedDate)}</h2>
        <span className="muted small">{selectedEvents.length} 项</span>
      </div>
      <div aria-live="polite">
        {selectedEvents.length ? <ul className="activity-agenda-list">
          {selectedEvents.map(({ entry, phase }) => <li className="activity-agenda-entry" data-game={entry.game} key={eventKey(entry)}>
            <div className="activity-agenda-meta"><span>{games[entry.game].name} · {kindNames[entry.kind]}</span>
              {phase !== "ongoing" && <span>{phases[phase].title}</span>}
            </div>
            <strong>{entry.title}</strong>
            {entry.detail && <p className="small muted activity-agenda-detail">{entry.detail}</p>}
            <dl className="activity-hours">
              <dt>开始</dt><dd>{entry.startAt == null ? "时间待定" : deadlineFormat.format(entry.startAt * 1000)}</dd>
              <dt>截止</dt><dd>{deadlineFormat.format(entry.endAt * 1000)}</dd>
            </dl>
          </li>)}
        </ul> : <p className="muted activity-empty">{emptyMessage}</p>}
      </div>
    </section>
  </div>;
}
