// Frontend boundary: the renderer only ever receives sanitized snapshots.
// Secrets stay in the Rust backend (Credential Manager) and never cross here.

export type ProviderId = "antigravity" | "claude" | "codex" | "kimi";

export interface QuotaWindow {
  id: string;
  label: string;
  used_percent: number;
  resets_at_unix: number | null;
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
  detail: string | null;
}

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
        win("gemini-5h", "Gemini · 5h", 34, now, 3 * 3600),
        win("gemini-7d", "Gemini · 7d", 58, now, 4 * 86400),
        win("claude-gpt-5h", "Claude/GPT · 5h", 71, now, 3600),
      ],
      balances: [],
      status: { kind: "ok" },
      fetched_at_unix: now,
      stale: false,
      detail: null,
    },
    {
      provider: "claude",
      plan: "Claude Max (demo)",
      windows: [win("5h", "5 hour", 42, now, 2 * 3600), win("7d", "7 day", 63, now, 3 * 86400)],
      balances: [{ label: "Extra usage", amount: 12.5, currency: "USD" }],
      status: { kind: "ok" },
      fetched_at_unix: now,
      stale: false,
      detail: null,
    },
    {
      provider: "codex",
      plan: "ChatGPT Plus (demo)",
      windows: [win("5h", "5 hour", 18, now, 4 * 3600), win("7d", "7 day", 27, now, 5 * 86400)],
      balances: [{ label: "Credits", amount: 3, currency: "USD" }],
      status: { kind: "ok" },
      fetched_at_unix: now,
      stale: false,
      detail: null,
    },
    {
      provider: "kimi",
      plan: "Kimi Code (demo)",
      windows: [win("5h", "5 hour", 85, now, 1800), win("7d", "7 day", 46, now, 2 * 86400)],
      balances: [{ label: "Booster wallet", amount: 25, currency: "CNY" }],
      status: { kind: "ok" },
      fetched_at_unix: now,
      stale: false,
      detail: null,
    },
  ]);
}

export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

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
