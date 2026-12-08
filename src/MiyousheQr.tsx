import { invoke } from "@tauri-apps/api/core";
import { Check, RefreshCw, ScanLine } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { errorMessage, type Account } from "./model";

type LoginQr = { id: string; width: number; modules: boolean[]; expiresInSeconds: number };
type LoginStatus = "waiting" | "scanned" | "confirmed" | "expired" | "canceled";

const statusText: Record<LoginStatus, string> = {
  waiting: "请使用米游社 App 扫描二维码",
  scanned: "已扫码，请在手机上确认授权登录",
  confirmed: "已确认授权，正在读取角色与实时便笺…",
  expired: "二维码已过期，请重新生成",
  canceled: "扫码会话已结束，请重新生成",
};

const steps = [
  { id: "scan", label: "扫码" },
  { id: "confirm", label: "确认" },
  { id: "sync", label: "同步角色" },
] as const;

function formatCountdown(seconds: number) {
  const safe = Math.max(0, seconds);
  const mins = Math.floor(safe / 60);
  const secs = String(safe % 60).padStart(2, "0");
  return `${mins}:${secs}`;
}

function QrCanvas({ qr }: { qr: LoginQr }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const cell = 6;
  const border = 4;
  const size = (qr.width + border * 2) * cell;
  useEffect(() => {
    const context = canvas.current?.getContext("2d");
    if (!context) return;
    context.fillStyle = "#ffffff";
    context.fillRect(0, 0, size, size);
    context.fillStyle = "#18181b";
    qr.modules.forEach((dark, index) => {
      if (!dark) return;
      const x = (index % qr.width + border) * cell;
      const y = (Math.floor(index / qr.width) + border) * cell;
      context.fillRect(x, y, cell, cell);
    });
  }, [qr, size]);
  return <canvas ref={canvas} className="qr-image" width={size} height={size} role="img" aria-label="米游社登录二维码" />;
}

export function MiyousheQr({ existingId, setBusy, saved }: {
  existingId: string | null;
  setBusy: (busy: boolean) => void;
  saved: (accounts: Account[]) => void;
}) {
  const [qr, setQr] = useState<LoginQr | null>(null);
  const [status, setStatus] = useState<LoginStatus>("waiting");
  const [countdown, setCountdown] = useState(0);
  const [retry, setRetry] = useState(0);
  const [busy, setLocalBusy] = useState(false);
  const [error, setError] = useState("");
  const savedRef = useRef(saved);
  const mountedRef = useRef(true);

  useEffect(() => { savedRef.current = saved; }, [saved]);
  useEffect(() => {
    mountedRef.current = true;
    return () => { mountedRef.current = false; };
  }, []);

  useEffect(() => {
    if (!qr) return;
    return () => { void invoke("cancel_miyoushe_login", { id: qr.id }).catch(() => {}); };
  }, [qr]);

  const generate = useCallback(async () => {
    setQr(null);
    setStatus("waiting");
    setCountdown(0);
    setError("");
    setBusy(true);
    setLocalBusy(true);
    try {
      const nextQr = await invoke<LoginQr>("start_miyoushe_login", { existingId });
      if (!mountedRef.current) {
        void invoke("cancel_miyoushe_login", { id: nextQr.id }).catch(() => {});
        return;
      }
      setQr(nextQr);
      setCountdown(nextQr.expiresInSeconds);
    } catch (reason) {
      if (mountedRef.current) setError(errorMessage(reason));
    } finally {
      if (mountedRef.current) {
        setBusy(false);
        setLocalBusy(false);
      }
    }
  }, [existingId, setBusy]);

  useEffect(() => {
    void generate();
  }, [generate]);

  useEffect(() => {
    if (!qr || (status !== "waiting" && status !== "scanned")) return;
    const timer = window.setInterval(() => {
      setCountdown(current => {
        if (current <= 1) {
          setStatus("expired");
          return 0;
        }
        return current - 1;
      });
    }, 1000);
    return () => window.clearInterval(timer);
  }, [qr, status]);

  useEffect(() => {
    if (!qr || status === "expired" || status === "canceled") return;
    const id = qr.id;
    let active = true;
    let timer: number;

    async function check() {
      try {
        const next = await invoke<LoginStatus>("poll_miyoushe_login", { id });
        if (!active) return;
        setStatus(next);
        if (next === "waiting" || next === "scanned") {
          timer = window.setTimeout(check, 1600);
        } else if (next === "confirmed") {
          setBusy(true);
          setLocalBusy(true);
          try {
            const accounts = await invoke<Account[]>("finish_miyoushe_login", { id });
            if (active) savedRef.current(accounts);
          } finally {
            if (active) {
              setBusy(false);
              setLocalBusy(false);
            }
          }
        }
      } catch (reason) {
        if (active) setError(errorMessage(reason));
      }
    }

    timer = window.setTimeout(check, 800);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [qr, retry, setBusy]);

  const activeStep = status === "confirmed" ? 2 : status === "scanned" ? 1 : 0;
  const expiredOrCanceled = status === "expired" || status === "canceled";

  return <div className="qr-login" aria-busy={busy}>
    <p className="form-description">读取该米游社账号下绑定的原神、崩铁国服角色与实时便笺，登录凭据由 Windows 加密保存。</p>
    <ol className="qr-steps" aria-label="扫码登录进度">
      {steps.map((step, index) => {
        const state = index < activeStep ? "done" : index === activeStep && qr ? "active" : "idle";
        return <li key={step.id} className="qr-step" data-state={state}>
          <span className="qr-step-dot">{state === "done" ? <Check size={12} aria-hidden="true" /> : index + 1}</span>
          <span>{step.label}</span>
        </li>;
      })}
    </ol>
    <div className="qr-stage">
      {qr ? <div className="qr-frame" data-dimmed={expiredOrCanceled || undefined}>
        <QrCanvas qr={qr} />
        {expiredOrCanceled && <div className="qr-overlay">
          <button type="button" className="button primary" disabled={busy} onClick={() => void generate()}>
            <RefreshCw size={15} aria-hidden="true" />点击刷新二维码
          </button>
        </div>}
      </div> : busy ? <div className="qr-skeleton" aria-label="正在生成二维码">
        <div className="skeleton-shimmer qr-skeleton-box" />
      </div> : <div className="qr-skeleton qr-placeholder">
        <ScanLine size={28} aria-hidden="true" />
      </div>}
    </div>
    {qr && !error && <p className="qr-status" role="status">
      <span>{statusText[status]}</span>
      {(status === "waiting" || status === "scanned") && <span className="mono qr-countdown">
        剩余 {formatCountdown(countdown)}
      </span>}
    </p>}
    {error && <p className="notice error" role="alert">{error}</p>}
    <div className="dialog-actions">
      {qr && error && <button className="button secondary" type="button" disabled={busy} onClick={() => {
        setError("");
        setRetry(value => value + 1);
      }}>{status === "confirmed" ? "重试读取" : "继续检查"}</button>}
      {status !== "confirmed" || error ? <button className="button primary" type="button" disabled={busy} onClick={() => void generate()}>
        <RefreshCw size={15} className={busy && !qr ? "spin" : undefined} aria-hidden="true" />
        {qr ? "重新生成二维码" : busy ? "正在生成…" : "生成二维码"}
      </button> : null}
    </div>
  </div>;
}
