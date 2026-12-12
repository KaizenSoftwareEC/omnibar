import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import {
  DEFAULT_SETTINGS,
  PROVIDER_NAMES,
  fetchHistory,
  fetchSettings,
  fetchSnapshots,
  isTauri,
  sortAlphabetical,
  updateSettingsRemote,
  type AppSettings,
  type ProviderId,
  type ProviderSnapshot,
  type UsageSample,
} from "./api";
import { detectLanguage, isSupportedLanguage, setLanguage } from "./i18n";
import { THEMES, isThemeId, type ThemeId } from "./themes/registry";
import { Button } from "./components/ui/Button";
import { Card } from "./components/ui/Card";
import { Chip } from "./components/ui/Chip";
import { Input } from "./components/ui/Input";
import { Select } from "./components/ui/Select";
import { QuotaBar, windowLabel } from "./components/QuotaBar";
import { UsageTrendChart } from "./components/UsageTrendChart";
import { DailyUsageBars } from "./components/DailyUsageBars";
import { ProviderIcon } from "./components/ProviderIcon";
import { ResizeHandles, WindowTitleBar } from "./components/WindowControls";
import { ThemePreviewCard } from "./components/ThemePreviewCard";
import { AnimatedBackground } from "./components/AnimatedBackground";
import { MONO_FONT_OPTIONS, UI_FONT_OPTIONS, resolveFontStack } from "./fonts/registry";
import "./themes.css";
import "./app.css";

type ThemeSetting = ThemeId | string;

/** Panel pages, phone-style (reference navigation): Overview first, then one
 * page per provider, always alphabetical. */
export const PROVIDER_ORDER = (Object.keys(PROVIDER_NAMES) as ProviderId[]).sort((a, b) =>
  PROVIDER_NAMES[a].localeCompare(PROVIDER_NAMES[b]),
);
export type PanelPage = "overview" | ProviderId;
export const PANEL_PAGES: PanelPage[] = ["overview", ...PROVIDER_ORDER];

/** Humanize raw provider plan ids ("LEVEL_ADVANCED", "standard-tier", "pro"). */
function displayPlan(plan: string): string {
  const cleaned = plan.replace(/^LEVEL[_ ]/i, "").replace(/[_-]+/g, " ").trim();
  if (!cleaned) return plan;
  return cleaned.charAt(0).toUpperCase() + cleaned.slice(1);
}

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
        <span className="provider-title">
          <ProviderIcon provider={snap.provider} size={20} />
          <h2>{PROVIDER_NAMES[snap.provider]}</h2>
        </span>
        <StatusChip t={t} snap={snap} />
      </header>
      {snap.plan && <p className="plan">{displayPlan(snap.plan)}</p>}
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

/** One clickable summary row on the Overview page (first panel page). */
function OverviewRow({
  t,
  snap,
  threshold,
  onOpen,
}: {
  t: TFunction;
  snap: ProviderSnapshot;
  threshold: number;
  onOpen: () => void;
}) {
  const worst = snap.windows.reduce<number | null>(
    (acc, w) => Math.min(acc ?? 100, 100 - w.used_percent),
    null,
  );
  const critical = snap.status.kind === "ok" && worst !== null && worst < threshold;
  const balances = snap.balances
    .map((b) => `${t(b.label, { defaultValue: b.label })}: ${b.amount.toFixed(2)} ${b.currency}`)
    .join(" · ");
  return (
    <div
      className={`overview-row${critical ? " critical" : ""}`}
      role="button"
      tabIndex={0}
      onClick={onOpen}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onOpen();
        }
      }}
    >
      <div className="ov-main">
        <span className="ov-name">
          <ProviderIcon provider={snap.provider} size={16} />
          <h2>{PROVIDER_NAMES[snap.provider]}</h2>
        </span>
        {snap.plan && <p className="plan">{displayPlan(snap.plan)}</p>}
        {balances && <p className="ov-balances">{balances}</p>}
      </div>
      <div className="ov-meter">
        {snap.windows.map((w) => {
          const left = 100 - w.used_percent;
          return (
            <div key={w.id} className="mini-row">
              <span className="mini-label">{windowLabel(t, w)}</span>
              <div className="mini-bar">
                <div
                  className={`mini-fill${left < threshold ? " critical" : ""}`}
                  style={{ width: `${Math.min(100, Math.max(0, w.used_percent))}%` }}
                />
              </div>
              <span>{Math.round(left)}%</span>
            </div>
          );
        })}
      </div>
      <StatusChip t={t} snap={snap} />
    </div>
  );
}

function AutostartRow({ t }: { t: TFunction }) {
  const [enabled, setEnabled] = useState<boolean | null>(null);
  useEffect(() => {
    if (!isTauri) {
      setEnabled(false);
      return;
    }
    let cancelled = false;
    void import("@tauri-apps/plugin-autostart")
      .then((m) => m.isEnabled())
      .then((v) => {
        if (!cancelled) setEnabled(v);
      })
      .catch(() => {
        if (!cancelled) setEnabled(false);
      });
    return () => {
      cancelled = true;
    };
  }, []);
  const toggle = async () => {
    if (!isTauri || enabled === null) return;
    try {
      const m = await import("@tauri-apps/plugin-autostart");
      if (enabled) await m.disable();
      else await m.enable();
      setEnabled(!enabled);
    } catch {
      /* keep previous state */
    }
  };
  return (
    <div className="secret-row">
      <label>{t("settings.autostart")}</label>
      <Button variant={enabled ? "primary" : "ghost"} onClick={() => void toggle()} disabled={enabled === null}>
        {enabled ? t("settings.autostartOn") : t("settings.autostartOff")}
      </Button>
    </div>
  );
}

export interface LoginInfo {
  provider: ProviderId;
  kind: "code" | "waiting" | "kimi";
  url?: string;
  userCode?: string;
}

interface SettingsContentProps {
  t: TFunction;
  snaps: ProviderSnapshot[];
  onLogin: (p: ProviderId) => void;
  loginInfo: LoginInfo | null;
  loginCode: string;
  onLoginCode: (v: string) => void;
  onCompleteLogin: () => void;
  onCancelLogin: () => void;
  loginMsg: string;
  secrets: Partial<Record<ProviderId, string>>;
  onSecretChange: (p: ProviderId, v: string) => void;
  onSaveSecret: (p: ProviderId) => void;
  onRemoveSecret: (p: ProviderId) => void;
  settings: AppSettings;
  onUpdate: (partial: Partial<AppSettings>) => void;
  intervalInput: string;
  thresholdInput: string;
  onInterval: (v: string) => void;
  onThreshold: (v: string) => void;
  onApplyConfig: () => void;
  saveMsg: string;
}

/** Shared by the standalone Settings window and the in-panel fallback view. */
function SettingsContent(props: SettingsContentProps) {
  const { t } = props;
  const [tab, setTab] = useState<"accounts" | "appearance" | "general">("accounts");
  const [addingProvider, setAddingProvider] = useState<ProviderId | null>(null);
  const [sidebarQuery, setSidebarQuery] = useState("");
  const [systemFonts, setSystemFonts] = useState<string[]>([]);
  useEffect(() => {
    if (!isTauri) return;
    void (async () => {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        setSystemFonts(await invoke<string[]>("list_fonts"));
      } catch {
        /* curated options remain */
      }
    })();
  }, []);
  const withSystemFonts = (curated: readonly { id: string; label: string; stack: string }[]) => [
    ...curated.map((o) => ({ value: o.id, label: o.label })),
    ...systemFonts
      .filter(
        (f) =>
          !curated.some(
            (o) => o.label === f || o.label.startsWith(`${f} (`) || o.stack.includes(`"${f}"`),
          ),
      )
      .map((f) => ({ value: f, label: f })),
  ];
  const uiFontOptions = withSystemFonts(UI_FONT_OPTIONS);
  const monoFontOptions = withSystemFonts(MONO_FONT_OPTIONS);
  const configuredProviders = PROVIDER_ORDER.filter((provider) => {
    const snap = props.snaps.find((x) => x.provider === provider);
    return snap ? snap.status.kind !== "auth_required" : false;
  });
  // Once the provider being added becomes configured, close its form.
  useEffect(() => {
    if (
      addingProvider &&
      props.snaps.some((s) => s.provider === addingProvider && s.status.kind !== "auth_required")
    ) {
      setAddingProvider(null);
    }
  }, [addingProvider, props.snaps]);
  const navItems: { id: "accounts" | "appearance" | "general"; label: string; icon: string }[] = [
    { id: "accounts", label: t("settings.tabAccounts"), icon: "◉" },
    { id: "appearance", label: t("settings.tabAppearance"), icon: "✦" },
    { id: "general", label: t("settings.tabGeneral"), icon: "⚙" },
  ];
  const filteredNav = navItems.filter((item) =>
    item.label.toLowerCase().includes(sidebarQuery.trim().toLowerCase()),
  );
  const providerRow = (provider: ProviderId) => {
        const s = props.snaps.find((x) => x.provider === provider);
        return (
          <div key={provider} className="secret-row">
            <label htmlFor={`secret-${provider}`} className="secret-provider">
              <ProviderIcon provider={provider} size={15} />
              {PROVIDER_NAMES[provider]}
            </label>
            <Input
              id={`secret-${provider}`}
              type="password"
              autoComplete="off"
              placeholder={s?.status.kind === "ok" ? t("settings.placeholderSaved") : t("settings.placeholderEmpty")}
              value={props.secrets[provider] ?? ""}
              onChange={(e) => props.onSecretChange(provider, e.target.value)}
            />
            <Button variant="primary" onClick={() => props.onLogin(provider)}>
              {t("auth.login")}
            </Button>
            <Button onClick={() => { props.onSaveSecret(provider); if (provider === addingProvider) setAddingProvider(null); }}>{t("settings.save")}</Button>
            <Button variant="ghost" onClick={() => props.onRemoveSecret(provider)}>
              {t("settings.remove")}
            </Button>
          </div>
        );
  };

  const providerMethodText: Record<ProviderId, string> = {
    antigravity: t("settings.methodAntigravity"),
    claude: t("settings.methodClaude"),
    codex: t("settings.methodCodex"),
    kimi: t("settings.methodKimi"),
  };

  return (
    <Card className="settings">
      <div className="settings-layout">
        <aside className="settings-sidebar">
          <div className="sidebar-search">
            <Input
              value={sidebarQuery}
              onChange={(e) => setSidebarQuery(e.target.value)}
              placeholder={t("settings.search")}
              aria-label={t("settings.search")}
            />
          </div>
          <div className="sidebar-caption">{t("settings.categories")}</div>
          {filteredNav.map((item) => (
            <button
              key={item.id}
              type="button"
              className={`sidebar-item${tab === item.id ? " active" : ""}`}
              aria-pressed={tab === item.id}
              onClick={() => setTab(item.id)}
            >
              <span aria-hidden="true">{item.icon}</span>
              {item.label}
            </button>
          ))}
        </aside>
        <div className="settings-main">
          <h2>{navItems.find((i) => i.id === tab)?.label}</h2>
      {tab === "accounts" && (<>
      <p className="detail">{t("settings.description")}</p>
      {configuredProviders.map((provider) => providerRow(provider))}
      {configuredProviders.length === 0 && !addingProvider && (
        <p className="detail">{t("settings.providersEmpty")}</p>
      )}
      {configuredProviders.length < PROVIDER_ORDER.length &&
        (!addingProvider ? (
          <div className="login-actions">
            <Button variant="ghost" onClick={() => setAddingProvider(PROVIDER_ORDER.find((p) => !configuredProviders.includes(p)) ?? null)}>
              + {t("settings.addProvider")}
            </Button>
          </div>
        ) : (
          <div className="add-provider-box">
            <p className="detail">{t("settings.selectProvider")}</p>
            <div className="provider-picker">
              {PROVIDER_ORDER.filter((p) => !configuredProviders.includes(p)).map((p) => (
                <Button key={p} variant={addingProvider === p ? "primary" : "ghost"} onClick={() => setAddingProvider(p)}>
                  <ProviderIcon provider={p} size={15} /> {PROVIDER_NAMES[p]}
                </Button>
              ))}
            </div>
            <p className="detail">{providerMethodText[addingProvider]}</p>
            {providerRow(addingProvider)}
            <div className="login-actions">
              <Button variant="ghost" onClick={() => setAddingProvider(null)}>
                {t("auth.cancel")}
              </Button>
            </div>
          </div>
        ))}
      {props.loginInfo && (
        <div className="login-box">
          <strong>
            {t("auth.login")} · {PROVIDER_NAMES[props.loginInfo.provider]}
          </strong>
          {props.loginInfo.kind === "kimi" && (
            <>
              <p className="detail">{t("auth.kimiInstruction")}</p>
              <div className="login-code">{props.loginInfo.userCode}</div>
              {props.loginInfo.url && (
                <a className="login-url" href={props.loginInfo.url} target="_blank" rel="noreferrer">
                  {props.loginInfo.url}
                </a>
              )}
            </>
          )}
          {props.loginInfo.kind === "code" && (
            <>
              <p className="detail">{t("auth.pasteCode")}</p>
              <Input
                value={props.loginCode}
                onChange={(e) => props.onLoginCode(e.target.value)}
                placeholder="code#state"
                aria-label={t("auth.pasteCode")}
              />
              <div className="login-actions">
                <Button variant="primary" onClick={() => props.onCompleteLogin()}>
                  {t("auth.complete")}
                </Button>
              </div>
            </>
          )}
          {props.loginInfo.kind === "waiting" && <p className="detail">{t("auth.waiting")}</p>}
          {props.loginInfo.url && props.loginInfo.kind !== "kimi" && (
            <a className="login-url" href={props.loginInfo.url} target="_blank" rel="noreferrer">
              {props.loginInfo.url}
            </a>
          )}
          <div className="login-actions">
            <Button variant="ghost" onClick={() => props.onCancelLogin()}>
              {t("auth.cancel")}
            </Button>
          </div>
        </div>
      )}
      </>)}
      {props.loginMsg && <p className="detail">{props.loginMsg}</p>}
      {tab === "appearance" && (<>
      <p className="detail">{t("settings.themePreview")}</p>
      {(["core", "animated", "popular"] as const).map((cat) => (
        <div key={cat}>
          <h3 className="theme-cat-title">
            {
              {
                core: t("settings.themeCatCore"),
                animated: t("settings.themeCatAnimated"),
                popular: t("settings.themeCatPopular"),
              }[cat]
            }
          </h3>
          <div className="theme-grid">
            {THEMES.filter((th) => (th as { category?: string }).category === cat).map((th) => (
              <ThemePreviewCard
                key={th.id}
                id={th.id}
                label={th.label}
                active={props.settings.theme === th.id}
                onSelect={(id) => props.onUpdate({ theme: id })}
                sky={"sky" in th ? th.sky : undefined}
                scene={"scene" in th ? th.scene : undefined}
              />
            ))}
          </div>
        </div>
      ))}
      <div className="secret-row">
        <label>{t("settings.font")}</label>
        <Select
          ariaLabel={t("settings.font")}
          value={props.settings.font}
          options={uiFontOptions}
          onChange={(v) => props.onUpdate({ font: v })}
        />
      </div>
      <div className="secret-row">
        <label>{t("settings.monoFont")}</label>
        <Select
          ariaLabel={t("settings.monoFont")}
          value={props.settings.mono_font}
          options={monoFontOptions}
          onChange={(v) => props.onUpdate({ mono_font: v })}
        />
      </div>
      </>)}
      {tab === "general" && (<>
      <div className="secret-row">
        <label>{t("app.language")}</label>
        <Select
          ariaLabel={t("app.language")}
          value={isSupportedLanguage(props.settings.language) ? props.settings.language : "en"}
          options={[
            { value: "en", label: "English" },
            { value: "es", label: "Español" },
          ]}
          onChange={(v) => props.onUpdate({ language: v })}
        />
      </div>
      <div className="secret-row">
        <label htmlFor="cfg-interval">{t("settings.refreshInterval")}</label>
        <Input
          id="cfg-interval"
          type="text"
          inputMode="numeric"
          value={props.intervalInput}
          onChange={(e) => props.onInterval(e.target.value)}
        />
      </div>
      <div className="secret-row">
        <label htmlFor="cfg-threshold">{t("settings.alertThreshold")}</label>
        <Input
          id="cfg-threshold"
          type="text"
          inputMode="numeric"
          value={props.thresholdInput}
          onChange={(e) => props.onThreshold(e.target.value)}
        />
      </div>
      <AutostartRow t={t} />
      <h3 className="theme-cat-title">{t("settings.surfaces")}</h3>
      <div className="secret-row">
        <label>{t("settings.widgetOnStartup")}</label>
        <Button
          variant={props.settings.widget_on_startup ? "primary" : "ghost"}
          onClick={() => props.onUpdate({ widget_on_startup: !props.settings.widget_on_startup })}
        >
          {props.settings.widget_on_startup ? t("settings.autostartOn") : t("settings.autostartOff")}
        </Button>
      </div>
      <div className="secret-row">
        <label>{t("settings.panelOnStartup")}</label>
        <Button
          variant={props.settings.panel_on_startup ? "primary" : "ghost"}
          onClick={() => props.onUpdate({ panel_on_startup: !props.settings.panel_on_startup })}
        >
          {props.settings.panel_on_startup ? t("settings.autostartOn") : t("settings.autostartOff")}
        </Button>
      </div>
      <div className="secret-row">
        <span />
        <Button onClick={() => props.onApplyConfig()}>{t("settings.apply")}</Button>
      </div>
      </>)}
      {props.saveMsg && <p className="detail">{props.saveMsg}</p>}
        </div>
      </div>
    </Card>
  );
}

function applyFonts(s: AppSettings) {
  const root = document.documentElement.style;
  root.setProperty("--font", resolveFontStack(UI_FONT_OPTIONS, s.font, "sans-serif"));
  root.setProperty("--mono", resolveFontStack(MONO_FONT_OPTIONS, s.mono_font, "monospace"));
}

function browserSettings(): AppSettings {
  const theme = localStorage.getItem("omnibar-theme");
  const font = localStorage.getItem("omnibar-font");
  const monoFont = localStorage.getItem("omnibar-mono-font");
  return {
    ...DEFAULT_SETTINGS,
    language: detectLanguage(),
    theme: theme && isThemeId(theme) ? theme : DEFAULT_SETTINGS.theme,
    font: font?.trim() ? (font as string) : DEFAULT_SETTINGS.font,
    mono_font: monoFont?.trim() ? (monoFont as string) : DEFAULT_SETTINGS.mono_font,
    widget_on_startup: localStorage.getItem("omnibar-widget-startup") === "1",
    panel_on_startup: localStorage.getItem("omnibar-panel-startup") === "1",
  };
}

export default function App() {
  const { t, i18n } = useTranslation();
  const [settings, setSettings] = useState<AppSettings>(() => browserSettings());
  const [theme, setTheme] = useState<ThemeSetting>(settings.theme);
  const [snaps, setSnaps] = useState<ProviderSnapshot[]>([]);
  const [history, setHistory] = useState<UsageSample[]>([]);
  // Only configured providers appear anywhere (panel, pager, widget).
  const configuredSnaps = sortAlphabetical(snaps.filter((s) => s.status.kind !== "auth_required"));
  const panelPages: PanelPage[] = [
    "overview",
    ...PROVIDER_ORDER.filter((id) => configuredSnaps.some((s) => s.provider === id)),
  ];
  const [loading, setLoading] = useState(false);
  const [secrets, setSecrets] = useState<Partial<Record<ProviderId, string>>>({});
  const [saveMsg, setSaveMsg] = useState("");
  const [intervalInput, setIntervalInput] = useState(String(settings.refresh_interval_minutes));
  const [thresholdInput, setThresholdInput] = useState(String(settings.alert_threshold_percent));
  const [loginInfo, setLoginInfo] = useState<LoginInfo | null>(null);
  const [loginCode, setLoginCode] = useState("");
  const [loginMsg, setLoginMsg] = useState("");
  const [pageIndex, setPageIndex] = useState(0);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const wheelLockRef = useRef(0);
  const dragStartXRef = useRef<number | null>(null);
  const widgetDragRef = useRef<{ x: number; y: number; dragging: boolean } | null>(null);
  const suppressWidgetClickRef = useRef(false);
  const nowSec = Math.floor(Date.now() / 1000);
  const threshold = settings.alert_threshold_percent;

  const applySettings = useCallback((s: AppSettings) => {
    setSettings(s);
    setTheme(s.theme);
    applyFonts(s);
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
      if (partial.font) localStorage.setItem("omnibar-font", partial.font);
      if (partial.mono_font) localStorage.setItem("omnibar-mono-font", partial.mono_font);
      if (partial.widget_on_startup !== undefined)
        localStorage.setItem("omnibar-widget-startup", partial.widget_on_startup ? "1" : "0");
      if (partial.panel_on_startup !== undefined)
        localStorage.setItem("omnibar-panel-startup", partial.panel_on_startup ? "1" : "0");
      applySettings(next);
    },
    [applySettings, settings, t],
  );

  const refresh = useCallback(async () => {
    setLoading(true);
    try {
      const { snaps: s } = await fetchSnapshots();
      setSnaps(s);
      setHistory(await fetchHistory());
    } finally {
      setLoading(false);
    }
  }, []);

  const goToPage = useCallback((index: number) => {
    setPageIndex(Math.min(Math.max(0, index), panelPages.length - 1));
  }, []);

  const openSettings = useCallback(async () => {
    if (isTauri) {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("open_settings");
        return;
      } catch {
        /* fall through to the in-panel settings view */
      }
    }
    setSettingsOpen(true);
  }, []);


  useEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);

  useEffect(() => {
    applyFonts(browserSettings());
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Track maximized state so window corners go square (Windows behavior).
  useEffect(() => {
    if (!isTauri) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    void (async () => {
      try {
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        const win = getCurrentWindow();
        const apply = async () => {
          document.documentElement.dataset.windowState = (await win.isMaximized())
            ? "maximized"
            : "windowed";
        };
        await apply();
        const unlistenFn = await win.onResized(() => {
          void apply();
        });
        if (cancelled) unlistenFn();
        else unlisten = unlistenFn;
      } catch {
        /* window API unavailable */
      }
    })();
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    void refresh();
    void fetchSettings().then((s) => {
      if (s) applySettings(s);
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [refresh]);

  // Backend pushes fresh snapshots every refresh cycle (tray menu / timer),
  // and settings updates whenever ANY window changes them (live sync across
  // panel, widget and settings: theme, fonts, language, intervals…).
  useEffect(() => {
    if (!isTauri) return;
    const unlistens: (() => void)[] = [];
    let cancelled = false;
    void (async () => {
      try {
        const { listen } = await import("@tauri-apps/api/event");
        const [snapListen, settingsListen] = await Promise.all([
          listen<ProviderSnapshot[]>("snapshots-updated", (e) => {
            setSnaps(sortAlphabetical(e.payload));
          }),
          listen<AppSettings>("settings-updated", (e) => {
            applySettings(e.payload);
          }),
        ]);
        if (cancelled) {
          snapListen();
          settingsListen();
        } else {
          unlistens.push(snapListen, settingsListen);
        }
      } catch {
        /* offline */
      }
    })();
    return () => {
      cancelled = true;
      unlistens.forEach((fn) => fn());
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Arrow-key paging (skipped while typing in a field).
  useEffect(() => {
    if (settingsOpen) return;
    const onKey = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement | null;
      if (el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA")) return;
      if (e.key === "ArrowRight") goToPage(pageIndex + 1);
      else if (e.key === "ArrowLeft") goToPage(pageIndex - 1);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [goToPage, pageIndex, settingsOpen]);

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

  const removeSecret = async (provider: ProviderId) => {
    if (!isTauri) {
      setSaveMsg(t("settings.desktopOnly"));
      return;
    }
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("delete_secret", { provider });
      setSecrets((s) => ({ ...s, [provider]: "" }));
      setSaveMsg(t("settings.removed", { provider: PROVIDER_NAMES[provider] }));
      void refresh();
    } catch {
      setSaveMsg(t("settings.saveFailed", { provider: PROVIDER_NAMES[provider] }));
    }
  };

  const startLogin = async (provider: ProviderId) => {
    setLoginMsg("");
    setLoginCode("");
    if (!isTauri) {
      setLoginMsg(t("auth.desktopOnly"));
      return;
    }
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      if (provider === "kimi") {
        const info = await invoke<{ user_code: string; verification_url: string }>("start_kimi_login");
        setLoginInfo({ provider, kind: "kimi", userCode: info.user_code, url: info.verification_url || undefined });
      } else if (provider === "claude") {
        const url = await invoke<string>("start_claude_login");
        setLoginInfo({ provider, kind: "code", url });
      } else if (provider === "codex") {
        const url = await invoke<string>("start_codex_login");
        setLoginInfo({ provider, kind: "waiting", url });
      } else if (provider === "antigravity") {
        const url = await invoke<string>("start_antigravity_login");
        setLoginInfo({ provider, kind: "waiting", url });
      }
    } catch {
      setLoginMsg(t("auth.failed"));
    }
  };

  const completeLogin = async () => {
    if (!loginInfo || loginInfo.kind !== "code" || !loginCode.trim()) return;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("complete_claude_login", { code: loginCode.trim() });
      setSaveMsg(t("settings.saved", { provider: PROVIDER_NAMES[loginInfo.provider] }));
      setLoginInfo(null);
      void refresh();
    } catch {
      setLoginMsg(t("auth.failed"));
    }
  };

  const cancelLogin = async () => {
    const provider = loginInfo?.provider;
    setLoginInfo(null);
    setLoginCode("");
    setLoginMsg("");
    if (provider && isTauri) {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("cancel_login", { provider });
      } catch {
        /* already cleared locally */
      }
    }
  };

  // Poll backend login status (Kimi device / Codex+Antigravity loopback).
  // The flows themselves run in the backend; this only observes the outcome.
  useEffect(() => {
    if (!loginInfo || !isTauri || loginInfo.kind === "code") return;
    const provider = loginInfo.provider;
    const kind = loginInfo.kind;
    const id = window.setInterval(async () => {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const status = await invoke<string>("auth_login_status", { provider });
        if (status === "complete") {
          window.clearInterval(id);
          setSaveMsg(t("settings.saved", { provider: PROVIDER_NAMES[provider] }));
          setLoginInfo(null);
          void refresh();
        } else if (status.startsWith("failed")) {
          window.clearInterval(id);
          setLoginMsg(`${t("auth.failed")} (${status})`);
          setLoginInfo(null);
        }
      } catch {
        /* keep polling until timeout */
      }
    }, kind === "kimi" ? 5000 : 3000);
    return () => window.clearInterval(id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [loginInfo?.kind, loginInfo?.provider]);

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

  const windowParam = new URLSearchParams(location.search).get("window");
  const widgetMode = windowParam === "widget";
  const cards = useMemo(() => snaps, [snaps]);
  const currentPage: PanelPage = panelPages[Math.min(pageIndex, panelPages.length - 1)] ?? "overview";
  const providerSnap =
    currentPage === "overview" ? undefined : snaps.find((s) => s.provider === currentPage);
  const currentThemeDef = THEMES.find((th) => th.id === settings.theme) ?? THEMES[0];
  const defAny = currentThemeDef as {
    scene?: string; sky?: string[]; veil?: number; cell?: number;
    bg?: string; text?: string; accent?: string;
  };
  const animatedDef = {
    scene: defAny.scene,
    sky: defAny.sky,
    veil: defAny.veil,
    cell: defAny.cell,
    bg: defAny.bg ?? "#06080f",
    text: defAny.text ?? "#f3f6f9",
    accent: defAny.accent ?? "#7fb4ca",
  };
  const animatedColors = {
    bg: animatedDef.bg,
    text: animatedDef.text,
    muted: animatedDef.text,
    accent: animatedDef.accent,
    info: animatedDef.accent,
    success: "#8fe3b0",
    warning: "#f2c879",
    danger: "#ff8fa3",
    light: animatedDef.text,
  };
  const settingsProps: SettingsContentProps = {
    t,
    snaps,
    onLogin: (p) => void startLogin(p),
    loginInfo,
    loginCode,
    onLoginCode: setLoginCode,
    onCompleteLogin: () => void completeLogin(),
    onCancelLogin: () => void cancelLogin(),
    loginMsg,
    secrets,
    onSecretChange: (p, v) => setSecrets((prev) => ({ ...prev, [p]: v })),
    onSaveSecret: (p) => void saveSecret(p),
    onRemoveSecret: (p) => void removeSecret(p),
    settings,
    onUpdate: (partial) => void updateSettings(partial),
    intervalInput,
    thresholdInput,
    onInterval: setIntervalInput,
    onThreshold: setThresholdInput,
    onApplyConfig: () => void saveConfiguration(),
    saveMsg,
  };

  if (widgetMode) {
    // Barrita view: compact strip — one segment per provider + tightest
    // window with its 24h sparkline. Clicking opens the extended panel.
    const worstEntry = cards
      .flatMap((snap) => snap.windows.map((w) => ({ snap, w, left: 100 - w.used_percent })))
      .sort((a, b) => a.left - b.left)[0];
    const sparkSamples = worstEntry
      ? history
          .filter(
            (h) =>
              h.provider === worstEntry.snap.provider &&
              h.window_id === worstEntry.w.id &&
              h.sampled_at_unix >= nowSec - 86400,
          )
          .sort((a, b) => a.sampled_at_unix - b.sampled_at_unix)
      : [];
    const spark = sparkSamples
      .map((h, i) => {
        const x = sparkSamples.length < 2 ? 0 : 1 + (i / (sparkSamples.length - 1)) * 116;
        const y = 20 - (Math.min(100, Math.max(0, h.used_percent)) / 100) * 18;
        return `${x.toFixed(1)},${y.toFixed(1)}`;
      })
      .join(" ");
    const openBarPanel = async () => {
      if (isTauri) {
        try {
          const { invoke } = await import("@tauri-apps/api/core");
          await invoke("open_panel");
          return;
        } catch {
          /* fall through */
        }
      }
      location.href = location.pathname;
    };
    return (
      <main
        className="widget-bar"
        data-theme={theme}
        role="button"
        tabIndex={0}
        title={t("widget.openPanel")}
        onClick={() => {
          // A drag just ended: the click that follows must not open the panel.
          if (suppressWidgetClickRef.current) {
            suppressWidgetClickRef.current = false;
            return;
          }
          void openBarPanel();
        }}
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          widgetDragRef.current = { x: e.clientX, y: e.clientY, dragging: false };
        }}
        onPointerMove={async (e) => {
          const d = widgetDragRef.current;
          if (!d || d.dragging) return;
          if (Math.hypot(e.clientX - d.x, e.clientY - d.y) > 6) {
            d.dragging = true;
            suppressWidgetClickRef.current = true;
            if (isTauri) {
              try {
                const { getCurrentWindow } = await import("@tauri-apps/api/window");
                await getCurrentWindow().startDragging();
              } catch {
                /* window gone */
              }
            }
          }
        }}
        onPointerUp={() => {
          widgetDragRef.current = null;
        }}
        onPointerCancel={() => {
          widgetDragRef.current = null;
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            void openBarPanel();
          }
        }}
      >
        <div className="widget-top">
          <strong>{t("app.title")}</strong>
          <div className="widget-segs">
            {configuredSnaps.map((snap) => {
              const tightest = snap.windows.reduce(
                (acc, w) => (acc === null || w.used_percent > acc.used_percent ? w : acc),
                null as (typeof snap.windows)[number] | null,
              );
              const left = tightest ? 100 - tightest.used_percent : 100;
              const crit = snap.status.kind === "ok" && left < threshold;
              return (
                <span key={snap.provider} className={`widget-seg${crit ? " critical" : ""}`} title={PROVIDER_NAMES[snap.provider]}>
                  <ProviderIcon provider={snap.provider} size={14} />
                  <span className="mini-bar widget-mini">
                    <span className={`mini-fill${crit ? " critical" : ""}`} style={{ width: `${tightest ? Math.min(100, Math.max(0, tightest.used_percent)) : 0}%` }} />
                  </span>
                </span>
              );
            })}
          </div>
        </div>
        <div className="widget-bottom">
          {worstEntry ? (
            <>
              <span className={worstEntry.left < threshold ? "widget-worst critical" : "widget-worst"}>
                {PROVIDER_NAMES[worstEntry.snap.provider]} · {windowLabel(t, worstEntry.w)} ·{" "}
                {t("quota.left", { percent: Math.round(worstEntry.left) })}
              </span>
              {spark && (
                <svg viewBox="0 0 118 22" className="widget-spark" aria-hidden="true" preserveAspectRatio="none">
                  <polyline points={spark} />
                </svg>
              )}
            </>
          ) : (
            <span>{t("widget.noData")}</span>
          )}
        </div>
      </main>
    );
  }

  if (windowParam === "settings") {
    // Standalone Settings window (tray menu / gear button), like references.
    return (
      <main className="app">
        <AnimatedBackground themeDef={animatedDef} colors={animatedColors} />
        <ResizeHandles />
        <WindowTitleBar title={t("app.title")} />
        <SettingsContent {...settingsProps} />
      </main>
    );
  }

  if (settingsOpen) {
    // In-panel fallback when there is no separate Tauri settings window.
    return (
      <main className="app">
        <AnimatedBackground themeDef={animatedDef} colors={animatedColors} />
        <WindowTitleBar title={t("app.title")} />
        <header className="app-head">
          <Button onClick={() => setSettingsOpen(false)}>‹ {t("nav.back")}</Button>
        </header>
        <SettingsContent {...settingsProps} />
      </main>
    );
  }

  return (
    <main
      className="app"
      onWheel={(e) => {
        if ((e.target as HTMLElement).closest(".ui-select")) return;
        const now = Date.now();
        if (now - wheelLockRef.current < 350 || Math.abs(e.deltaY) < 10) return;
        wheelLockRef.current = now;
        goToPage(pageIndex + (e.deltaY > 0 ? 1 : -1));
      }}
      onPointerDown={(e) => {
        if ((e.target as HTMLElement).closest("input,button,.ui-select,.window-titlebar")) return;
        dragStartXRef.current = e.clientX;
      }}
      onPointerUp={(e) => {
        const x = dragStartXRef.current;
        dragStartXRef.current = null;
        if (x === null) return;
        const dx = e.clientX - x;
        if (dx < -50) goToPage(pageIndex + 1);
        else if (dx > 50) goToPage(pageIndex - 1);
      }}
      onPointerCancel={() => {
        dragStartXRef.current = null;
      }}
    >
      <AnimatedBackground themeDef={animatedDef} colors={animatedColors} />
      <WindowTitleBar
        variant="closeOnly"
        title={
          currentPage === "overview"
            ? `${t("app.title")} · ${t("nav.overview")}`
            : PROVIDER_NAMES[currentPage]
        }
      />

      <div className="app-scroll">
      {currentPage === "overview" ? (
        <Card className="overview">
          {configuredSnaps.map((s) => (
            <OverviewRow
              key={s.provider}
              t={t}
              snap={s}
              threshold={threshold}
              onOpen={() => goToPage(panelPages.indexOf(s.provider))}
            />
          ))}
          {configuredSnaps.length === 0 && (
            <p className="detail">{loading ? t("app.loading") : t("settings.providersEmpty")}</p>
          )}
        </Card>
      ) : (
        <>
          <Button className="back-btn" onClick={() => goToPage(0)}>
            ‹ {t("nav.overview")}
          </Button>
          {providerSnap ? (
            <>
              <ProviderCard t={t} snap={providerSnap} nowSec={nowSec} threshold={threshold} />
              <UsageTrendChart t={t} snap={providerSnap} samples={history} nowSec={nowSec} />
              <DailyUsageBars t={t} locale={i18n.language} snap={providerSnap} samples={history} nowSec={nowSec} />
            </>
          ) : (
            <p className="detail">{loading ? t("app.loading") : t("app.empty")}</p>
          )}
        </>
      )}

      <div
        className="pager"
        role="tablist"
        aria-label={t("nav.page", { current: pageIndex + 1, total: panelPages.length })}
      >
        {panelPages.map((p, i) => (
          <Button
            key={p}
            className={`pager-dot${i === pageIndex ? " active" : ""}`}
            aria-label={p === "overview" ? t("nav.overview") : PROVIDER_NAMES[p]}
            aria-selected={i === pageIndex}
            onClick={() => goToPage(i)}
          />
        ))}
      </div>

      <footer className="app-foot">{t("app.footer")}</footer>
      </div>
    </main>
  );
}
