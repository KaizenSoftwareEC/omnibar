import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import {
  DEFAULT_SETTINGS,
  PROVIDER_NAMES,
  fetchSettings,
  fetchSnapshots,
  isTauri,
  sortAlphabetical,
  updateSettingsRemote,
  type AppSettings,
  type ProviderId,
  type ProviderSnapshot,
  type QuotaWindow,
} from "./api";
import { detectLanguage, isSupportedLanguage, setLanguage } from "./i18n";
import "./themes.css";
import "./app.css";

const THEMES = [
  { id: "glass", label: "Glass Midnight" },
  { id: "eva", label: "EVA Segmented" },
  { id: "terminal", label: "Terminal Console" },
  { id: "vapor", label: "Vapor Slabs" },
  { id: "paper", label: "Paper Brutalist" },
] as const;

type ThemeId = (typeof THEMES)[number]["id"];
type ThemeSetting = ThemeId | string;

function isTheme(v: string): v is ThemeId {
  return THEMES.some((t) => t.id === v);
}

/** Backend window labels are i18n keys ("window.5h") or legacy English text. */
function windowLabel(t: TFunction, w: QuotaWindow): string {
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

function fmtReset(t: TFunction, unix: number | null, nowSec: number): string {
  if (unix == null) return "";
  const d = Math.max(0, unix - nowSec);
  const when =
    d >= 86400 ? `${Math.round(d / 86400)}d` : d >= 3600 ? `${Math.round(d / 3600)}h` : d >= 60 ? `${Math.round(d / 60)}m` : "…";
  return t("quota.resetIn", { when });
}

function QuotaBar({ t, w, nowSec, threshold }: { t: TFunction; w: QuotaWindow; nowSec: number; threshold: number }) {
  const used = Math.min(100, Math.max(0, w.used_percent));
  const remaining = 100 - used;
  const cls = remaining < threshold ? "bar critical" : "bar";
  return (
    <div className="qrow">
      <div className="qrow-head">
        <span>{windowLabel(t, w)}</span>
        <span className="qrow-nums">
          {t("quota.left", { percent: Math.round(remaining) })} · {fmtReset(t, w.resets_at_unix, nowSec)}
        </span>
      </div>
      <div className={cls} role="progressbar" aria-valuenow={Math.round(used)} aria-valuemin={0} aria-valuemax={100}>
        <div className="bar-fill" style={{ width: `${used}%` }} />
      </div>
    </div>
  );
}

function StatusChip({ t, snap }: { t: TFunction; snap: ProviderSnapshot }) {
  const s = snap.status;
  if (s.kind === "ok") return <span className="chip ok">{t(snap.stale ? "status.stale" : "status.live")}</span>;
  if (s.kind === "auth_required") return <span className="chip bad">{t("status.loginRequired")}</span>;
  if (s.kind === "auth_expired") return <span className="chip bad">{t("status.sessionExpired")}</span>;
  if (s.kind === "rate_limited") return <span className="chip warn">{t("status.rateLimited")}</span>;
  return <span className="chip warn">{t("status.unavailable")}</span>;
}

function ProviderCard({ t, snap, nowSec, threshold }: { t: TFunction; snap: ProviderSnapshot; nowSec: number; threshold: number }) {
  const detail = snap.detail
    ? t(snap.detail, {
        count: snap.detail_value ?? undefined,
        code: snap.detail_value ?? undefined,
        defaultValue: snap.detail,
      })
    : null;
  return (
    <section className="card" data-provider={snap.provider}>
      <header className="card-head">
        <h2>{PROVIDER_NAMES[snap.provider]}</h2>
        <StatusChip t={t} snap={snap} />
      </header>
      {snap.plan && <p className="plan">{snap.plan}</p>}
      {snap.windows.map((w) => (
        <QuotaBar key={w.id} t={t} w={w} nowSec={nowSec} threshold={threshold} />
      ))}
      {snap.balances.length > 0 && (
        <div className="balances">
          {snap.balances.map((b) => (
            <span key={b.label} className="balance">
              {t(b.label, { defaultValue: b.label })}: {b.amount.toFixed(2)} {b.currency}
            </span>
          ))}
        </div>
      )}
      {detail && <p className="detail">{detail}</p>}
    </section>
  );
}

function browserSettings(): AppSettings {
  const theme = localStorage.getItem("omnibar-theme");
  return {
    ...DEFAULT_SETTINGS,
    language: detectLanguage(),
    theme: theme && isTheme(theme) ? theme : DEFAULT_SETTINGS.theme,
  };
}

export default function App() {
  const { t } = useTranslation();
  const [settings, setSettings] = useState<AppSettings>(() => browserSettings());
  const [theme, setTheme] = useState<ThemeSetting>(settings.theme);
  const [snaps, setSnaps] = useState<ProviderSnapshot[]>([]);
  const [demo, setDemo] = useState(false);
  const [loading, setLoading] = useState(false);
  const [secrets, setSecrets] = useState<Partial<Record<ProviderId, string>>>({});
  const [saveMsg, setSaveMsg] = useState("");
  const [intervalInput, setIntervalInput] = useState(String(settings.refresh_interval_minutes));
  const [thresholdInput, setThresholdInput] = useState(String(settings.alert_threshold_percent));
  const nowSec = Math.floor(Date.now() / 1000);
  const threshold = settings.alert_threshold_percent;

  const applySettings = useCallback((s: AppSettings) => {
    setSettings(s);
    setTheme(s.theme);
    setIntervalInput(String(s.refresh_interval_minutes));
    setThresholdInput(String(s.alert_threshold_percent));
    if (isSupportedLanguage(s.language)) void setLanguage(s.language);
  }, []);

  const updateSettings = useCallback(
    async (partial: Partial<AppSettings>) => {
      if (isTauri) {
        try {
          applySettings(await updateSettingsRemote(partial));
        } catch {
          setSaveMsg(t("settings.configFailed"));
        }
        return;
      }
      const next = { ...settings, ...partial };
      localStorage.setItem("omnibar-theme", next.theme);
      applySettings(next);
    },
    [applySettings, settings, t],
  );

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
    document.documentElement.dataset.theme = theme;
  }, [theme]);

  useEffect(() => {
    void refresh();
    void fetchSettings().then((s) => {
      if (s) applySettings(s);
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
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
      setSaveMsg(t("settings.desktopOnly"));
      return;
    }
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("save_secret", { provider, secret });
      setSecrets((s) => ({ ...s, [provider]: "" }));
      setSaveMsg(t("settings.saved", { provider: PROVIDER_NAMES[provider] }));
      void refresh();
    } catch {
      setSaveMsg(t("settings.saveFailed", { provider: PROVIDER_NAMES[provider] }));
    }
  };

  const saveConfiguration = async () => {
    const minutes = Number(intervalInput);
    const pct = Number(thresholdInput);
    if (!Number.isFinite(minutes) || minutes < 1 || minutes > 1440 || !Number.isFinite(pct) || pct < 0 || pct > 100) {
      setSaveMsg(t("settings.configFailed"));
      return;
    }
    await updateSettings({
      refresh_interval_minutes: Math.round(minutes),
      alert_threshold_percent: pct,
    });
    setSaveMsg(t("settings.configSaved"));
  };

  const widgetMode = new URLSearchParams(location.search).get("window") === "widget";
  const cards = useMemo(() => snaps, [snaps]);

  if (widgetMode) {
    const worst = cards
      .flatMap((s) => s.windows.map((w) => ({ name: PROVIDER_NAMES[s.provider], left: 100 - w.used_percent })))
      .sort((a, b) => a.left - b.left)[0];
    return (
      <main className="widget" data-theme={theme}>
        <strong>{t("app.title")}</strong>
        {worst ? (
          <span className={worst.left < threshold ? "widget-worst critical" : "widget-worst"}>
            {worst.name} · {t("quota.left", { percent: Math.round(worst.left) })}
          </span>
        ) : (
          <span>{t("widget.noData")}</span>
        )}
      </main>
    );
  }

  return (
    <main className="app">
      <header className="app-head">
        <h1>{t("app.title")}</h1>
        <div className="controls">
          <label>
            {t("app.language")}{" "}
            <select
              value={isSupportedLanguage(settings.language) ? settings.language : "en"}
              onChange={(e) => void updateSettings({ language: e.target.value })}
            >
              <option value="en">English</option>
              <option value="es">Español</option>
            </select>
          </label>
          <label>
            {t("app.theme")}{" "}
            <select value={theme} onChange={(e) => void updateSettings({ theme: e.target.value })}>
              {THEMES.map((th) => (
                <option key={th.id} value={th.id}>
                  {th.label}
                </option>
              ))}
            </select>
          </label>
          <button onClick={() => void refresh()} disabled={loading}>
            {loading ? t("app.refreshing") : t("app.refresh")}
          </button>
        </div>
      </header>

      {demo && <p className="demo-banner">{t("demo.banner")}</p>}

      <div className="cards">
        {cards.map((s) => (
          <ProviderCard key={s.provider} t={t} snap={s} nowSec={nowSec} threshold={threshold} />
        ))}
        {cards.length === 0 && <p className="detail">{t("app.loading")}</p>}
      </div>

      <section className="settings">
        <h2>{t("settings.title")}</h2>
        <p className="detail">{t("settings.description")}</p>
        {sortAlphabetical(snaps).map((s) => (
          <div key={s.provider} className="secret-row">
            <label htmlFor={`secret-${s.provider}`}>{PROVIDER_NAMES[s.provider]}</label>
            <input
              id={`secret-${s.provider}`}
              type="password"
              autoComplete="off"
              placeholder={s.status.kind === "ok" ? t("settings.placeholderSaved") : t("settings.placeholderEmpty")}
              value={secrets[s.provider] ?? ""}
              onChange={(e) => setSecrets((prev) => ({ ...prev, [s.provider]: e.target.value }))}
            />
            <button onClick={() => void saveSecret(s.provider)}>{t("settings.save")}</button>
          </div>
        ))}
        <h2 className="settings-sub">{t("settings.configuration")}</h2>
        <div className="secret-row">
          <label htmlFor="cfg-interval">{t("settings.refreshInterval")}</label>
          <input
            id="cfg-interval"
            type="number"
            min={1}
            max={1440}
            step={1}
            value={intervalInput}
            onChange={(e) => setIntervalInput(e.target.value)}
          />
        </div>
        <div className="secret-row">
          <label htmlFor="cfg-threshold">{t("settings.alertThreshold")}</label>
          <input
            id="cfg-threshold"
            type="number"
            min={0}
            max={100}
            step={5}
            value={thresholdInput}
            onChange={(e) => setThresholdInput(e.target.value)}
          />
        </div>
        <div className="secret-row">
          <span />
          <button onClick={() => void saveConfiguration()}>{t("settings.apply")}</button>
        </div>
        {saveMsg && <p className="detail">{saveMsg}</p>}
      </section>

      <footer className="app-foot">{t("app.footer")}</footer>
    </main>
  );
}
