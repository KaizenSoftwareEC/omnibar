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
} from "./api";
import { detectLanguage, isSupportedLanguage, setLanguage } from "./i18n";
import { THEMES, isThemeId, type ThemeId } from "./themes/registry";
import { Button } from "./components/ui/Button";
import { Card } from "./components/ui/Card";
import { Chip } from "./components/ui/Chip";
import { Input } from "./components/ui/Input";
import { Select } from "./components/ui/Select";
import { QuotaBar } from "./components/QuotaBar";
import "./themes.css";
import "./app.css";

type ThemeSetting = ThemeId | string;

function StatusChip({ t, snap }: { t: TFunction; snap: ProviderSnapshot }) {
  const s = snap.status;
  if (s.kind === "ok") return <Chip tone="ok">{t(snap.stale ? "status.stale" : "status.live")}</Chip>;
  if (s.kind === "auth_required") return <Chip tone="bad">{t("status.loginRequired")}</Chip>;
  if (s.kind === "auth_expired") return <Chip tone="bad">{t("status.sessionExpired")}</Chip>;
  if (s.kind === "rate_limited") return <Chip tone="warn">{t("status.rateLimited")}</Chip>;
  return <Chip tone="warn">{t("status.unavailable")}</Chip>;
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
    <Card data-provider={snap.provider}>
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
    </Card>
  );
}

function browserSettings(): AppSettings {
  const theme = localStorage.getItem("omnibar-theme");
  return {
    ...DEFAULT_SETTINGS,
    language: detectLanguage(),
    theme: theme && isThemeId(theme) ? theme : DEFAULT_SETTINGS.theme,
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
          <span>{t("app.language")}</span>
          <Select
            ariaLabel={t("app.language")}
            value={isSupportedLanguage(settings.language) ? settings.language : "en"}
            options={[
              { value: "en", label: "English" },
              { value: "es", label: "Español" },
            ]}
            onChange={(v) => void updateSettings({ language: v })}
          />
          <span>{t("app.theme")}</span>
          <Select
            ariaLabel={t("app.theme")}
            value={isThemeId(theme) ? theme : "glass"}
            options={THEMES.map((th) => ({ value: th.id, label: th.label }))}
            onChange={(v) => void updateSettings({ theme: v })}
          />
          <Button onClick={() => void refresh()} disabled={loading}>
            {loading ? t("app.refreshing") : t("app.refresh")}
          </Button>
        </div>
      </header>

      {demo && <p className="demo-banner">{t("demo.banner")}</p>}

      <div className="cards">
        {cards.map((s) => (
          <ProviderCard key={s.provider} t={t} snap={s} nowSec={nowSec} threshold={threshold} />
        ))}
        {cards.length === 0 && <p className="detail">{t("app.loading")}</p>}
      </div>

      <Card className="settings">
        <h2>{t("settings.title")}</h2>
        <p className="detail">{t("settings.description")}</p>
        {sortAlphabetical(snaps).map((s) => (
          <div key={s.provider} className="secret-row">
            <label htmlFor={`secret-${s.provider}`}>{PROVIDER_NAMES[s.provider]}</label>
            <Input
              id={`secret-${s.provider}`}
              type="password"
              autoComplete="off"
              placeholder={s.status.kind === "ok" ? t("settings.placeholderSaved") : t("settings.placeholderEmpty")}
              value={secrets[s.provider] ?? ""}
              onChange={(e) => setSecrets((prev) => ({ ...prev, [s.provider]: e.target.value }))}
            />
            <Button onClick={() => void saveSecret(s.provider)}>{t("settings.save")}</Button>
          </div>
        ))}
        <h2 className="settings-sub">{t("settings.configuration")}</h2>
        <div className="secret-row">
          <label htmlFor="cfg-interval">{t("settings.refreshInterval")}</label>
          <Input
            id="cfg-interval"
            type="text"
            inputMode="numeric"
            value={intervalInput}
            onChange={(e) => setIntervalInput(e.target.value)}
          />
        </div>
        <div className="secret-row">
          <label htmlFor="cfg-threshold">{t("settings.alertThreshold")}</label>
          <Input
            id="cfg-threshold"
            type="text"
            inputMode="numeric"
            value={thresholdInput}
            onChange={(e) => setThresholdInput(e.target.value)}
          />
        </div>
        <div className="secret-row">
          <span />
          <Button onClick={() => void saveConfiguration()}>{t("settings.apply")}</Button>
        </div>
        {saveMsg && <p className="detail">{saveMsg}</p>}
      </Card>

      <footer className="app-foot">{t("app.footer")}</footer>
    </main>
  );
}
