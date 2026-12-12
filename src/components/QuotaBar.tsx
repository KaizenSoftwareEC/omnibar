import type { TFunction } from "i18next";
import type { QuotaWindow } from "../api";
import "./QuotaBar.css";

/**
 * Domain component: one quota window as a themed segmented bar.
 * Backend labels are i18n keys ("window.5h") or legacy English text;
 * both are normalized through windowLabel().
 */
export function windowLabel(t: TFunction, w: QuotaWindow): string {
  const known: Record<string, string> = {
    "5 hour": "window.5h",
    "7 day": "window.7d",
    "1 hour": "window.1h",
    "1 day": "window.1d",
    "Total quota": "window.total",
    primary: "window.primary",
    secondary: "window.secondary",
    "code review": "window.codeReview",
  };
  const translatePart = (part: string): string => {
    if (part.startsWith("window.")) return t(part);
    const key = known[part];
    return key ? t(key) : part;
  };
  const [head, ...rest] = w.label.split(" · ");
  const translated = translatePart(head);
  return rest.length ? `${translated} · ${rest.map(translatePart).join(" · ")}` : translated;
}

export function fmtReset(t: TFunction, unix: number | null, nowSec: number): string {
  if (unix == null) return "";
  const d = Math.max(0, unix - nowSec);
  const when =
    d >= 86400 ? `${Math.round(d / 86400)}d` : d >= 3600 ? `${Math.round(d / 3600)}h` : d >= 60 ? `${Math.round(d / 60)}m` : "…";
  return t("quota.resetIn", { when });
}

export function QuotaBar({
  t,
  w,
  nowSec,
  threshold,
}: {
  t: TFunction;
  w: QuotaWindow;
  nowSec: number;
  threshold: number;
}) {
  const used = Math.min(100, Math.max(0, w.used_percent));
  const remaining = 100 - used;
  const cls = remaining < threshold ? "qbar critical" : "qbar";
  return (
    <div className="qrow">
      <div className="qrow-head">
        <span>{windowLabel(t, w)}</span>
        <span className="qrow-nums">
          {t("quota.left", { percent: Math.round(remaining) })} · {fmtReset(t, w.resets_at_unix, nowSec)}
        </span>
      </div>
      <div className={cls} role="progressbar" aria-valuenow={Math.round(used)} aria-valuemin={0} aria-valuemax={100}>
        <div className="qbar-fill" style={{ width: `${used}%` }} />
      </div>
    </div>
  );
}
