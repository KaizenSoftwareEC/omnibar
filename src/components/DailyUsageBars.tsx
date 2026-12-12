import type { TFunction } from "i18next";
import { computeDailyDeltas, type ProviderSnapshot, type UsageSample } from "../api";
import { Card } from "./ui/Card";
import { windowLabel } from "./QuotaBar";
import "./DailyUsageBars.css";

/** Last-7-days usage-change bars for the provider's longest window. */
export function DailyUsageBars({
  t,
  locale,
  snap,
  samples,
  nowSec,
}: {
  t: TFunction;
  locale: string;
  snap: ProviderSnapshot;
  samples: UsageSample[];
  nowSec: number;
}) {
  const primary =
    [...snap.windows].sort(
      (a, b) => (b.window_seconds ?? 0) - (a.window_seconds ?? 0),
    )[0] ??
    snap.windows.find((w) => /7d|week/i.test(`${w.id} ${w.label}`)) ??
    snap.windows[snap.windows.length - 1];
  if (!primary) return null;
  const deltas = computeDailyDeltas(samples, snap.provider, primary.id, nowSec);
  const max = Math.max(1, ...deltas.map((d) => d.delta_percent));
  const dayFmt = new Intl.DateTimeFormat(locale, { weekday: "short" });
  const numFmt = new Intl.DateTimeFormat(locale, { day: "numeric" });

  return (
    <Card className="daily-card">
      <div className="daily-head">
        <h2>{t("stats.dailyTitle")}</h2>
        <span className="daily-window">{windowLabel(t, primary)}</span>
      </div>
      <div className="daily-bars" role="img" aria-label={t("stats.dailyTitle")}>
        {deltas.map((d, i) => {
          const date = new Date(d.day_start_unix * 1000);
          const isToday = i === deltas.length - 1;
          return (
            <div key={d.day_start_unix} className="daily-col" title={`${date.toLocaleDateString(locale)}: +${d.delta_percent} pp`}>
              <div className="daily-value">{d.delta_percent > 0 ? `+${Math.round(d.delta_percent)}` : "0"}</div>
              <div
                className={`daily-bar${isToday ? " today" : ""}`}
                style={{ height: `${Math.max(2, (d.delta_percent / max) * 100)}%` }}
              />
              <div className="daily-label">
                {dayFmt.format(date)} {numFmt.format(date)}
              </div>
            </div>
          );
        })}
      </div>
    </Card>
  );
}
