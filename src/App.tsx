import { useCallback, useEffect, useMemo, useState } from "react";
import {
  PROVIDER_NAMES,
  fetchSnapshots,
  isTauri,
  sortAlphabetical,
  type ProviderId,
  type ProviderSnapshot,
  type QuotaWindow,
} from "./api";
import "./themes.css";
import "./app.css";

const THEMES = [
  { id: "glass", label: "Glass Midnight" },
  { id: "eva", label: "EVA Segmented" },
  { id: "vapor", label: "Vapor Slabs" },
  { id: "paper", label: "Paper Brutalist" },
] as const;

type ThemeId = (typeof THEMES)[number]["id"];
const CRITICAL_REMAINING = 20; // default alert threshold (S2), settings later

function fmtReset(unix: number | null, nowSec: number): string {
  if (unix == null) return "";
  const d = Math.max(0, unix - nowSec);
  if (d >= 86400) return `resets in ${Math.round(d / 86400)}d`;
  if (d >= 3600) return `resets in ${Math.round(d / 3600)}h`;
  if (d >= 60) return `resets in ${Math.round(d / 60)}m`;
  return "resetting…";
}

function QuotaBar({ w, nowSec }: { w: QuotaWindow; nowSec: number }) {
  const used = Math.min(100, Math.max(0, w.used_percent));
  const remaining = 100 - used;
  const cls = remaining < CRITICAL_REMAINING ? "bar critical" : "bar";
  return (
    <div className="qrow">
      <div className="qrow-head">
        <span>{w.label}</span>
        <span className="qrow-nums">
          {Math.round(remaining)}% left · {fmtReset(w.resets_at_unix, nowSec)}
        </span>
      </div>
      <div className={cls} role="progressbar" aria-valuenow={Math.round(used)} aria-valuemin={0} aria-valuemax={100}>
        <div className="bar-fill" style={{ width: `${used}%` }} />
      </div>
    </div>
  );
}

function StatusChip({ snap }: { snap: ProviderSnapshot }) {
  const s = snap.status;
  if (s.kind === "ok") return <span className="chip ok">{snap.stale ? "STALE" : "LIVE"}</span>;
  if (s.kind === "auth_required") return <span className="chip bad">LOGIN REQUIRED</span>;
  if (s.kind === "auth_expired") return <span className="chip bad">SESSION EXPIRED</span>;
  if (s.kind === "rate_limited") return <span className="chip warn">RATE LIMITED</span>;
  return <span className="chip warn">UNAVAILABLE</span>;
}

function ProviderCard({ snap, nowSec }: { snap: ProviderSnapshot; nowSec: number }) {
  return (
    <section className="card" data-provider={snap.provider}>
      <header className="card-head">
        <h2>{PROVIDER_NAMES[snap.provider]}</h2>
        <StatusChip snap={snap} />
      </header>
      {snap.plan && <p className="plan">{snap.plan}</p>}
      {snap.windows.map((w) => (
        <QuotaBar key={w.id} w={w} nowSec={nowSec} />
      ))}
      {snap.balances.length > 0 && (
        <div className="balances">
          {snap.balances.map((b) => (
            <span key={b.label} className="balance">
              {b.label}: {b.amount.toFixed(2)} {b.currency}
            </span>
          ))}
        </div>
      )}
      {snap.detail && <p className="detail">{snap.detail}</p>}
    </section>
  );
}

export default function App() {
  const [theme, setTheme] = useState<ThemeId>(() => {
    const saved = localStorage.getItem("omnibar-theme");
    return THEMES.some((t) => t.id === saved) ? (saved as ThemeId) : "glass";
  });
  const [snaps, setSnaps] = useState<ProviderSnapshot[]>([]);
  const [demo, setDemo] = useState(false);
  const [loading, setLoading] = useState(false);
  const [secrets, setSecrets] = useState<Partial<Record<ProviderId, string>>>({});
  const [saveMsg, setSaveMsg] = useState("");
  const nowSec = Math.floor(Date.now() / 1000);

  const refresh = useCallback(async () => {
    setLoading(true);
    try {
      const { snaps: s, demo: d } = await fetchSnapshots();
      setSnaps(s);
      setDemo(d);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    localStorage.setItem("omnibar-theme", theme);
    document.documentElement.dataset.theme = theme;
  }, [theme]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // Backend pushes fresh snapshots every refresh cycle (tray menu / timer).
  useEffect(() => {
    if (!isTauri) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    void import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen<ProviderSnapshot[]>("snapshots-updated", (e) => {
          setSnaps(sortAlphabetical(e.payload));
          setDemo(false);
        }),
      )
      .then((fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  const saveSecret = async (provider: ProviderId) => {
    const secret = (secrets[provider] ?? "").trim();
    if (!secret) return;
    if (!isTauri) {
      setSaveMsg("Saving keys works in the desktop app (Windows Credential Manager).");
      return;
    }
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("save_secret", { provider, secret });
      setSecrets((s) => ({ ...s, [provider]: "" }));
      setSaveMsg(`${PROVIDER_NAMES[provider]} saved to Credential Manager.`);
      void refresh();
    } catch {
      setSaveMsg(`Could not save ${PROVIDER_NAMES[provider]}.`);
    }
  };

  const widgetMode = new URLSearchParams(location.search).get("window") === "widget";
  const cards = useMemo(() => snaps, [snaps]);

  if (widgetMode) {
    // Floating desktop widget (?window=widget): worst remaining quota only.
    const worst = cards
      .flatMap((s) => s.windows.map((w) => ({ name: PROVIDER_NAMES[s.provider], left: 100 - w.used_percent })))
      .sort((a, b) => a.left - b.left)[0];
    return (
      <main className="widget" data-theme={theme}>
        <strong>OmniBar</strong>
        {worst ? (
          <span className={worst.left < CRITICAL_REMAINING ? "widget-worst critical" : "widget-worst"}>
            {worst.name} · {Math.round(worst.left)}% left
          </span>
        ) : (
          <span>no data</span>
        )}
      </main>
    );
  }

  return (
    <main className="app">
      <header className="app-head">
        <h1>OmniBar</h1>
        <div className="controls">
          <label>
            Theme{" "}
            <select value={theme} onChange={(e) => setTheme(e.target.value as ThemeId)}>
              {THEMES.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.label}
                </option>
              ))}
            </select>
          </label>
          <button onClick={() => void refresh()} disabled={loading}>
            {loading ? "Refreshing…" : "Refresh"}
          </button>
        </div>
      </header>

      {demo && <p className="demo-banner">SYNTHETIC DEMO · OFFLINE — no accounts connected</p>}

      <div className="cards">
        {cards.map((s) => (
          <ProviderCard key={s.provider} snap={s} nowSec={nowSec} />
        ))}
        {cards.length === 0 && <p className="detail">Loading quotas…</p>}
      </div>

      <section className="settings">
        <h2>Connect accounts</h2>
        <p className="detail">
          Paste an API key / OAuth token per provider. Stored only in the Windows
          Credential Manager, used only by the OmniBar backend — the official
          CLIs do <strong>not</strong> need to be installed.
        </p>
        {sortAlphabetical(snaps).map((s) => (
          <div key={s.provider} className="secret-row">
            <label htmlFor={`secret-${s.provider}`}>{PROVIDER_NAMES[s.provider]}</label>
            <input
              id={`secret-${s.provider}`}
              type="password"
              autoComplete="off"
              placeholder={s.status.kind === "ok" ? "•••• saved — paste to replace" : "paste token / API key"}
              value={secrets[s.provider] ?? ""}
              onChange={(e) => setSecrets((prev) => ({ ...prev, [s.provider]: e.target.value }))}
            />
            <button onClick={() => void saveSecret(s.provider)}>Save</button>
          </div>
        ))}
        {saveMsg && <p className="detail">{saveMsg}</p>}
      </section>

      <footer className="app-foot">Local-first · secrets stay in Windows Credential Manager · no telemetry</footer>
    </main>
  );
}
