import { useId, useMemo, useRef, useState } from "react";
import type { TFunction } from "i18next";
import {
  computeDailyDeltas,
  type ProviderSnapshot,
  type QuotaWindow,
  type UsageSample,
} from "../api";
import { Button } from "./ui/Button";
import { Card } from "./ui/Card";
import { windowLabel } from "./QuotaBar";
import "./UsageTrendChart.css";

const W = 560;
const H = 190;
const PAD = { l: 36, r: 10, t: 12, b: 24 };
const DAY = 86400;
const GAP = 1800; // samples further apart than 30 min break the line (reference behavior)

interface Series {
  window: QuotaWindow;
  points: UsageSample[];
}

function selectSeries(snap: ProviderSnapshot, samples: UsageSample[], now: number): Series[] {
  const isLong = (w: QuotaWindow) =>
    (w.window_seconds ?? 0) >= 604800 || /7d|week/i.test(`${w.id} ${w.label}`);
  const isShort = (w: QuotaWindow) =>
    (w.window_seconds ?? 0) === 18000 || /5h|session/i.test(`${w.id} ${w.label}`);
  const long = snap.windows.find(isLong);
  const short = snap.windows.find((w) => w.id !== long?.id && isShort(w));
  const picked = [short, long].filter(Boolean) as QuotaWindow[];
  const chosen = picked.length > 0 ? picked : snap.windows.slice(0, 2);
  return chosen.map((w) => ({
    window: w,
    points: samples
      .filter((s) => s.provider === snap.provider && s.window_id === w.id && s.sampled_at_unix >= now - DAY)
      .sort((a, b) => a.sampled_at_unix - b.sampled_at_unix),
  }));
}

function fmtTime(ts: number): string {
  return new Date(ts * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

export function downloadProviderCsv(snap: ProviderSnapshot, samples: UsageSample[]) {
  const rows = samples
    .filter((s) => s.provider === snap.provider)
    .sort((a, b) => a.sampled_at_unix - b.sampled_at_unix)
    .map(
      (s) =>
        `${s.sampled_at_unix},${s.provider},${s.window_id},"${s.window_label.replaceAll('"', '""')}",${s.used_percent}`,
    );
  const csv = ["sampled_at_unix,provider,window_id,window_label,used_percent", ...rows].join("\n");
  const url = URL.createObjectURL(new Blob([csv], { type: "text/csv" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = `omnibar-${snap.provider}-history.csv`;
  a.click();
  URL.revokeObjectURL(url);
}

/** 24h dual-line trend from locally sampled history (own polling, no CLI logs). */
export function UsageTrendChart({
  t,
  snap,
  samples,
  nowSec,
}: {
  t: TFunction;
  snap: ProviderSnapshot;
  samples: UsageSample[];
  nowSec: number;
}) {
  const rawId = useId().replaceAll(":", "");
  const [hover, setHover] = useState<number | null>(null);
  const wrapRef = useRef<HTMLDivElement>(null);

  const series = useMemo(() => selectSeries(snap, samples, nowSec), [snap, samples, nowSec]);
  const totalPoints = series.reduce((n, s) => n + s.points.length, 0);
  const x0 = nowSec - DAY;
  const x = (ts: number) => PAD.l + ((ts - x0) / DAY) * (W - PAD.l - PAD.r);
  const y = (v: number) => PAD.t + (1 - Math.min(100, Math.max(0, v)) / 100) * (H - PAD.t - PAD.b);

  const paths = series.map((s) => {
    let d = "";
    s.points.forEach((p, i) => {
      const gap = i > 0 && p.sampled_at_unix - s.points[i - 1].sampled_at_unix > GAP;
      d += `${gap || i === 0 ? "M" : "L"}${x(p.sampled_at_unix).toFixed(1)},${y(p.used_percent).toFixed(1)}`;
    });
    return d;
  });
  const gaps: { x1: number; x2: number }[] = [];
  for (const s of series) {
    for (let i = 1; i < s.points.length; i++) {
      if (s.points[i].sampled_at_unix - s.points[i - 1].sampled_at_unix > GAP) {
        gaps.push({ x1: x(s.points[i - 1].sampled_at_unix), x2: x(s.points[i].sampled_at_unix) });
      }
    }
  }
  const hoverValues = series.map((s) => {
    if (hover === null || s.points.length === 0) return null;
    let best: UsageSample | null = null;
    for (const p of s.points) {
      if (!best || Math.abs(p.sampled_at_unix - hover) < Math.abs(best.sampled_at_unix - hover)) best = p;
    }
    return best && Math.abs(best.sampled_at_unix - hover) <= GAP ? best : null;
  });
  const todayDelta = useMemo(() => {
    const primary = series[series.length - 1]?.window;
    if (!primary) return null;
    const deltas = computeDailyDeltas(samples, snap.provider, primary.id, nowSec);
    return deltas[deltas.length - 1]?.delta_percent ?? null;
  }, [series, samples, snap.provider, nowSec]);

  const onMove = (clientX: number) => {
    const el = wrapRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const ratio = (clientX - rect.left) / rect.width;
    setHover(Math.round(x0 + Math.min(1, Math.max(0, ratio)) * DAY));
  };

  return (
    <Card className="trend-card">
      <div className="trend-head">
        <h2>{t("stats.title")}</h2>
        {todayDelta !== null && <span className="trend-today">{t("stats.todayChange", { value: todayDelta })}</span>}
        <Button onClick={() => downloadProviderCsv(snap, samples)} disabled={totalPoints === 0}>
          {t("stats.export")}
        </Button>
      </div>
      <div className="trend-legend">
        {series.map((s, i) => (
          <span key={s.window.id} className="trend-legend-item">
            <span className={`trend-dot dot-${i}`} /> {windowLabel(t, s.window)}
          </span>
        ))}
      </div>
      {totalPoints < 2 ? (
        <p className="detail">{t("stats.notEnough")}</p>
      ) : (
        <div
          className="trend-wrap"
          ref={wrapRef}
          tabIndex={0}
          onMouseMove={(e) => onMove(e.clientX)}
          onMouseLeave={() => setHover(null)}
          onKeyDown={(e) => {
            if (e.key === "ArrowRight") setHover((h) => Math.min(nowSec, (h ?? x0) + 900));
            if (e.key === "ArrowLeft") setHover((h) => Math.max(x0, (h ?? nowSec) - 900));
          }}
        >
          <svg viewBox={`0 0 ${W} ${H}`} className="trend-svg" role="img" aria-label={t("stats.title")}>
            <defs>
              <pattern id={`hatch-${rawId}`} width="6" height="6" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
                <rect width="2" height="6" className="trend-hatch-line" />
              </pattern>
            </defs>
            {[0, 50, 100].map((v) => (
              <g key={v}>
                <line x1={PAD.l} x2={W - PAD.r} y1={y(v)} y2={y(v)} className="trend-grid" />
                <text x={PAD.l - 6} y={y(v) + 4} textAnchor="end" className="trend-axis">
                  {v}%
                </text>
              </g>
            ))}
            {gaps.map((g, i) => (
              <rect key={i} x={g.x1} y={PAD.t} width={Math.max(1, g.x2 - g.x1)} height={H - PAD.t - PAD.b} fill={`url(#hatch-${rawId})`} />
            ))}
            {paths.map((d, i) => (
              <path key={i} d={d} className={`trend-line line-${i}`} />
            ))}
            {hover !== null && (
              <g>
                <line x1={x(hover)} x2={x(hover)} y1={PAD.t} y2={H - PAD.b} className="trend-hover-line" />
                {hoverValues.map(
                  (p, i) =>
                    p && <circle key={i} cx={x(p.sampled_at_unix)} cy={y(p.used_percent)} r="3.5" className={`trend-point point-${i}`} />,
                )}
              </g>
            )}
            {[x0, x0 + DAY / 2, nowSec].map((ts) => (
              <text key={ts} x={x(ts)} y={H - 6} textAnchor="middle" className="trend-axis">
                {fmtTime(ts)}
              </text>
            ))}
          </svg>
          {hover !== null && (
            <div className="trend-tooltip" style={{ left: `${(x(hover) / W) * 100}%` }}>
              <div className="trend-tooltip-time">{new Date(hover * 1000).toLocaleString([], { hour: "2-digit", minute: "2-digit", day: "2-digit", month: "short" })}</div>
              {series.map((s, i) => {
                const p = hoverValues[i];
                return (
                  <div key={s.window.id}>
                    {windowLabel(t, s.window)}: {p ? `${Math.round(p.used_percent)}%` : "—"}
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}
    </Card>
  );
}
