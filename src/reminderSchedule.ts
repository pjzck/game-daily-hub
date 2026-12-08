import type { Game } from "./model";

export const day = 86_400;
export const deadlineFormat = new Intl.DateTimeFormat("zh-CN", {
  month: "short", day: "numeric", hour: "2-digit", minute: "2-digit",
  hourCycle: "h23", timeZone: "Asia/Shanghai",
});

export const kindNames = { activity: "活动", pool: "卡池" } as const;
export type Kind = keyof typeof kindNames;

export interface Reminder {
  title: string;
  detail?: string;
  startAt: number | null;
  endAt: number;
}

export interface ReminderEntry extends Reminder {
  game: Game;
  kind: Kind;
}
