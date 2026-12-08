import type { Game } from "./model";

export const day = 86_400;
export const deadlineFormat = new Intl.DateTimeFormat("zh-CN", {
  month: "short", day: "numeric", hour: "2-digit", minute: "2-digit",
  hourCycle: "h23", timeZone: "Asia/Shanghai",
});

export const kindNames = { activity: "活动", pool: "卡池" } as const;
export type Kind = keyof typeof kindNames;

export type SubCategoryTone =
  | "character"
  | "weapon"
  | "special"
  | "standard"
  | "endgame"
  | "bonus"
  | "event"
  | "longterm";

export interface SubCategory {
  key: string;
  label: string;
  tone: SubCategoryTone;
  order: number;
}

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

export function classifyReminder(entry: ReminderEntry): SubCategory {
  const title = entry.title;
  const text = entry.detail ? `${title} ${entry.detail}` : title;

  if (entry.kind === "pool") {
    switch (entry.game) {
      case "genshin":
        if (/神铸赋形|武器/.test(text)) return { key: "weapon", label: "武器池", tone: "weapon", order: 2 };
        if (/集录/.test(text)) return { key: "special", label: "集录池", tone: "special", order: 3 };
        return { key: "character", label: "角色池", tone: "character", order: 1 };
      case "starrail":
        if (/光锥|流光定影|真意之汇/.test(title)) return { key: "weapon", label: "光锥池", tone: "weapon", order: 2 };
        if (/联动/.test(title)) return { key: "special", label: "联动池", tone: "special", order: 3 };
        return { key: "character", label: "角色池", tone: "character", order: 1 };
      case "arknights":
        if (/限定寻访/.test(title)) return { key: "character-limited", label: "限定寻访", tone: "character", order: 1 };
        if (/甄选|联合行动|卫戍/.test(title)) return { key: "special", label: "特殊寻访", tone: "special", order: 3 };
        if (/中坚寻访/.test(title)) return { key: "standard-classic", label: "中坚寻访", tone: "standard", order: 4 };
        if (/常驻标准寻访/.test(title)) return { key: "standard-norm", label: "标准轮换", tone: "standard", order: 5 };
        return { key: "character", label: "限时寻访", tone: "character", order: 2 };
      case "reverse1999":
        return { key: "character", label: "限时征集", tone: "character", order: 1 };
    }
  }

  if (/幽境危战|深境螺旋|幻想真境剧诗|混沌回忆|虚构叙事|末日幻影|异相仲裁|危机合约|人工梦游|醒梦域/.test(title)) {
    return { key: "endgame", label: "高难挑战", tone: "endgame", order: 1 };
  }
  if (/移涌|位面分裂|异器盈界|花藏繁生|双倍|签到|巡星之礼|好礼/.test(title)) {
    return { key: "bonus", label: "福利 / 双倍", tone: "bonus", order: 2 };
  }
  if (/魔神任务|区域探索|探索限时|开拓任务|砺行修远|千音雅集|新手自选/.test(title)) {
    return { key: "longterm", label: "任务 / 探索", tone: "longterm", order: 4 };
  }
  return { key: "event", label: "限时活动", tone: "event", order: 3 };
}
