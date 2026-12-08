import { Channel } from "@tauri-apps/api/core";

export interface Progress {
  completed: number;
  total: number;
  label: string;
}

export function createProgressChannel(onUpdate: (progress: Progress) => void): Channel<Progress> {
  const channel = new Channel<Progress>();
  channel.onmessage = onUpdate;
  return channel;
}

export function progressPercent(progress: Progress | null): number | null {
  if (!progress || progress.total <= 0) return null;
  return Math.max(0, Math.min(100, Math.round((progress.completed / progress.total) * 100)));
}

export function progressRatio(progress: Progress | null): string | null {
  if (!progress || progress.total <= 0) return null;
  return `${Math.min(progress.completed, progress.total)}/${progress.total}`;
}

export function formatProgressLabel(progress: Progress | null, idleText: string, busyPrefix: string): string {
  const ratio = progressRatio(progress);
  const pct = progressPercent(progress);
  if (ratio !== null && pct !== null) {
    return `${busyPrefix} ${ratio} · ${pct}%`;
  }
  return idleText;
}

export function InlineProgress({ progress, fallback }: { progress: Progress | null; fallback: string }) {
  const pct = progressPercent(progress);
  const ratio = progressRatio(progress);
  const text = progress?.label?.trim() || fallback;

  return (
    <div className="inline-progress" role="status" aria-live="polite">
      <div className="inline-progress-meta">
        <span className="inline-progress-stage">{text}</span>
        {(ratio !== null || pct !== null) && (
          <span className="inline-progress-stats tabular">
            {ratio !== null ? ratio : ""}
            {ratio !== null && pct !== null ? " · " : ""}
            {pct !== null ? `${pct}%` : ""}
          </span>
        )}
      </div>
      <div className="inline-progress-track" aria-hidden="true">
        <div
          className={"inline-progress-fill" + (pct === null ? " indeterminate" : "")}
          style={pct !== null ? { width: `${pct}%` } : undefined}
        />
      </div>
    </div>
  );
}
