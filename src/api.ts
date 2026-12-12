// Frontend boundary: the renderer only ever receives sanitized snapshots.
// Secrets stay in the Rust backend (Credential Manager) and never cross here.

export type ProviderId = "antigravity" | "claude" | "codex" | "kimi";

export interface QuotaWindow {
  id: string;
  label: string;
  used_percent: number;
  resets_at_unix: number | null;
  window_seconds?: number | null;
}

/** One sanitized historical sample (mirrors omnibar-core history::UsageSample). */
export interface UsageSample {
  provider: ProviderId;
  window_id: string;
  window_label: string;
  used_percent: number;
  sampled_at_unix: number;
}

export interface Balance {
  label: string;
  amount: number;
  currency: string;
}

export type SnapshotStatus =
  | { kind: "ok" }
  | { kind: "auth_required" }
  | { kind: "auth_expired" }
  | { kind: "rate_limited"; retry_after_secs: number | null }
  | { kind: "unavailable" };

export interface ProviderSnapshot {
  provider: ProviderId;
  plan: string | null;
  windows: QuotaWindow[];
  balances: Balance[];
  status: SnapshotStatus;
  fetched_at_unix: number;
  stale: boolean;
  /** i18n key from the backend (src/locales/*.json) or sanitized fallback text. */
  detail: string | null;
  detail_value: number | null;
}

/** Persisted user configuration (backend settings.json in the desktop app). */
export interface AppSettings {
  language: string;
  theme: string;
  font: string;
  mono_font: string;
  refresh_interval_minutes: number;
  alert_threshold_percent: number;
  widget_on_startup: boolean;
  panel_on_startup: boolean;
}

export const DEFAULT_SETTINGS: AppSettings = {
  language: "en",
  theme: "gentle",
  font: "system",
  mono_font: "consolas",
  refresh_interval_minutes: 5,
  alert_threshold_percent: 20,
  widget_on_startup: false,
  panel_on_startup: false,
};

export const PROVIDER_NAMES: Record<ProviderId, string> = {
  antigravity: "Antigravity",
  claude: "Claude",
  codex: "Codex",
  kimi: "Kimi",
};

/** Alphabetical by display name, always (S1) — enforced here too, not just in Rust. */
export function sortAlphabetical(snaps: ProviderSnapshot[]): ProviderSnapshot[] {
  return [...snaps].sort((a, b) =>
    PROVIDER_NAMES[a.provider].localeCompare(PROVIDER_NAMES[b.provider]),
  );
}

/** Samples recorded by the desktop backend; empty outside the desktop app. */
export async function fetchHistory(): Promise<UsageSample[]> {
  if (!isTauri) return [];
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<UsageSample[]>("get_history");
  } catch {
    return [];
  }
}

export interface DayDelta {
  day_start_unix: number;
  delta_percent: number;
}

/** Mirror of omnibar-core daily_deltas (UTC day buckets, baseline = last prior sample). */
export function computeDailyDeltas(
  samples: UsageSample[],
  provider: ProviderId,
  windowId: string,
  nowSec: number,
): DayDelta[] {
  const series = samples
    .filter((s) => s.provider === provider && s.window_id === windowId)
    .sort((a, b) => a.sampled_at_unix - b.sampled_at_unix);
  const todayStart = Math.floor(nowSec / 86400) * 86400;
  const out: DayDelta[] = [];
  for (let ago = 6; ago >= 0; ago--) {
    const dayStart = todayStart - ago * 86400;
    const dayEnd = dayStart + 86400;
    const prev = [...series].reverse().find((s) => s.sampled_at_unix < dayStart);
    const inDay = series.filter((s) => s.sampled_at_unix >= dayStart && s.sampled_at_unix < dayEnd);
    const delta =
      inDay.length > 0
        ? Math.max(0, inDay[inDay.length - 1].used_percent - (prev?.used_percent ?? inDay[0].used_percent))
        : 0;
    out.push({ day_start_unix: dayStart, delta_percent: Math.round(delta * 10) / 10 });
  }
  return out;
}

export const isTauri =
  typeof window !== "undefined" &&
  ("__TAURI_INTERNALS__" in window || "__TAURI__" in window || window.location.protocol === "tauri:");

/** Desktop app: persisted settings from the Rust backend (null outside it). */
export async function fetchSettings(): Promise<AppSettings | null> {
  if (!isTauri) return null;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<AppSettings>("get_settings");
  } catch {
    return null;
  }
}

/** Desktop app: merge-update persisted settings; returns the saved result. */
export async function updateSettingsRemote(partial: Partial<AppSettings>): Promise<AppSettings> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<AppSettings>("update_settings", {
    language: partial.language ?? null,
    theme: partial.theme ?? null,
    font: partial.font ?? null,
    monoFont: partial.mono_font ?? null,
    refreshIntervalMinutes: partial.refresh_interval_minutes ?? null,
    alertThresholdPercent: partial.alert_threshold_percent ?? null,
    widgetOnStartup: partial.widget_on_startup ?? null,
    panelOnStartup: partial.panel_on_startup ?? null,
  });
}

/** Fetch sanitized snapshots from the Rust backend. Real data only — never synthetic. */
export async function fetchSnapshots(): Promise<{ snaps: ProviderSnapshot[] }> {
  if (!isTauri) return { snaps: [] };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const snaps = await invoke<ProviderSnapshot[]>("get_snapshots");
    return { snaps: sortAlphabetical(snaps) };
  } catch {
    return { snaps: [] };
  }
}
