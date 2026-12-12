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
  refresh_interval_minutes: number;
  alert_threshold_percent: number;
}

export const DEFAULT_SETTINGS: AppSettings = {
  language: "en",
  theme: "glass",
  refresh_interval_minutes: 5,
  alert_threshold_percent: 20,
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

function win(id: string, label: string, used: number, now: number, secs: number): QuotaWindow {
  return { id, label, used_percent: used, resets_at_unix: now + secs };
}

/** Synthetic offline data. Mirrors crates/omnibar-core/src/lib.rs demo_snapshots. */
export function demoSnapshots(now = Math.floor(Date.now() / 1000)): ProviderSnapshot[] {
  return sortAlphabetical([
    {
      provider: "antigravity",
      plan: "Google AI Pro (demo)",
      windows: [
        win("gemini-5h", "Gemini · window.5h", 34, now, 3 * 3600),
        win("gemini-7d", "Gemini · window.7d", 58, now, 4 * 86400),
        win("claude-gpt-5h", "Claude/GPT · window.5h", 71, now, 3600),
      ],
      balances: [],
      status: { kind: "ok" },
      fetched_at_unix: now,
      stale: false,
      detail: null,
      detail_value: null,
    },
    {
      provider: "claude",
      plan: "Claude Max (demo)",
      windows: [win("5h", "window.5h", 42, now, 2 * 3600), win("7d", "window.7d", 63, now, 3 * 86400)],
      balances: [{ label: "balance.extraUsageLeft", amount: 12.5, currency: "USD" }],
      status: { kind: "ok" },
      fetched_at_unix: now,
      stale: false,
      detail: null,
      detail_value: null,
    },
    {
      provider: "codex",
      plan: "ChatGPT Plus (demo)",
      windows: [win("5h", "window.5h", 18, now, 4 * 3600), win("7d", "window.7d", 27, now, 5 * 86400)],
      balances: [{ label: "balance.credits", amount: 3, currency: "USD" }],
      status: { kind: "ok" },
      fetched_at_unix: now,
      stale: false,
      detail: null,
      detail_value: null,
    },
    {
      provider: "kimi",
      plan: "Kimi Code (demo)",
      windows: [win("5h", "window.5h", 85, now, 1800), win("7d", "window.7d", 46, now, 2 * 86400)],
      balances: [{ label: "balance.boosterWallet", amount: 25, currency: "CNY" }],
      status: { kind: "ok" },
      fetched_at_unix: now,
      stale: false,
      detail: null,
      detail_value: null,
    },
  ]);
}

/** Deterministic synthetic 7-day history for the browser demo. */
export function demoHistory(now = Math.floor(Date.now() / 1000)): UsageSample[] {
  const out: UsageSample[] = [];
  let seed = 42;
  const rand = () => {
    seed = (seed * 1664525 + 1013904223) >>> 0;
    return seed / 4294967296;
  };
  for (const snap of demoSnapshots(now)) {
    for (const w of snap.windows) {
      const span = 7 * 86400;
      const drift = 18 + rand() * 35;
      for (let ts = now - span; ts <= now; ts += 3 * 3600) {
        const progress = (ts - (now - span)) / span;
        const used = Math.min(
          98,
          Math.max(0, w.used_percent - drift * (1 - progress) + Math.sin(ts / 200000) * 3 + rand() * 2),
        );
        out.push({
          provider: snap.provider,
          window_id: w.id,
          window_label: w.label,
          used_percent: Math.round(used * 10) / 10,
          sampled_at_unix: ts,
        });
      }
    }
  }
  return out;
}

/** Desktop: samples recorded by the backend. Browser: synthetic demo history. */
export async function fetchHistory(): Promise<UsageSample[]> {
  if (!isTauri) return demoHistory();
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

export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/** Desktop app: persisted settings from the Rust backend (null in browser demo). */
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
    refreshIntervalMinutes: partial.refresh_interval_minutes ?? null,
    alertThresholdPercent: partial.alert_threshold_percent ?? null,
  });
}

/** Fetch sanitized snapshots from the Rust backend; offline demo outside Tauri. */
export async function fetchSnapshots(): Promise<{ snaps: ProviderSnapshot[]; demo: boolean }> {
  if (!isTauri) return { snaps: demoSnapshots(), demo: true };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const snaps = await invoke<ProviderSnapshot[]>("get_snapshots");
    return { snaps: sortAlphabetical(snaps), demo: false };
  } catch {
    return { snaps: demoSnapshots(), demo: true };
  }
}
