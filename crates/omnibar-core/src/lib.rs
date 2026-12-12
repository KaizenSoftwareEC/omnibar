//! OmniBar core: sanitized provider snapshots only. Secrets never appear in
//! these types; they live behind [`SecretStore`] in the backend and are never
//! returned to the frontend renderer.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub mod auth;
pub mod history;
pub mod providers;
use std::fmt;
use std::sync::Mutex;

/// AI plan providers supported by OmniBar v1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderId {
    Antigravity,
    Claude,
    Codex,
    Kimi,
}

impl ProviderId {
    /// All providers in display order: alphabetical by display name (S1).
    pub fn all_ordered() -> [ProviderId; 4] {
        let mut all = [
            ProviderId::Antigravity,
            ProviderId::Claude,
            ProviderId::Codex,
            ProviderId::Kimi,
        ];
        all.sort_by_key(|p| p.display_name());
        all
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            ProviderId::Antigravity => "Antigravity",
            ProviderId::Claude => "Claude",
            ProviderId::Codex => "Codex",
            ProviderId::Kimi => "Kimi",
        }
    }

    /// Stable id used in the OS credential vault (never shown to the user).
    pub fn vault_id(&self) -> &'static str {
        match self {
            ProviderId::Antigravity => "antigravity",
            ProviderId::Claude => "claude",
            ProviderId::Codex => "codex",
            ProviderId::Kimi => "kimi",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuotaWindow {
    /// Machine id, e.g. "5h", "7d", "monthly".
    pub id: String,
    pub label: String,
    /// 0..=100 (values outside are clamped when parsed).
    pub used_percent: f64,
    /// Unix seconds when this window resets, if the provider reports it.
    pub resets_at_unix: Option<i64>,
    pub window_seconds: Option<u64>,
}

impl QuotaWindow {
    pub fn remaining_percent(&self) -> f64 {
        (100.0 - self.used_percent).clamp(0.0, 100.0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Balance {
    pub label: String,
    pub amount: f64,
    /// ISO-ish currency code or symbol as reported ("USD", "CNY", "credits").
    pub currency: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SnapshotStatus {
    Ok,
    /// No credential stored yet for this provider.
    AuthRequired,
    /// Stored credential rejected/expired; user must re-login.
    AuthExpired,
    RateLimited {
        retry_after_secs: Option<u64>,
    },
    /// Provider unreachable or response unusable; `stale` data may be shown.
    Unavailable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderSnapshot {
    pub provider: ProviderId,
    pub plan: Option<String>,
    pub windows: Vec<QuotaWindow>,
    pub balances: Vec<Balance>,
    pub status: SnapshotStatus,
    pub fetched_at_unix: i64,
    /// True when this is last-known-good data shown after a failed refresh.
    pub stale: bool,
    /// i18n key (e.g. "detail.loginClaude") OR sanitized fallback text when the
    /// key is not in the frontend dictionary. Never secrets or raw bodies.
    /// The renderer translates known keys; see src/locales/*.json.
    pub detail: Option<String>,
    /// Optional numeric interpolation value for `detail` (HTTP code, counts…).
    pub detail_value: Option<i64>,
}

impl ProviderSnapshot {
    pub fn sort_key(&self) -> &'static str {
        self.provider.display_name()
    }
}

/// Sort snapshots alphabetically by provider display name (S1).
pub fn sort_snapshots(snaps: &mut [ProviderSnapshot]) {
    snaps.sort_by_key(|s| s.sort_key());
}

/// Below this remaining percent a window is considered critical (default 20%, S2).
pub const CRITICAL_REMAINING_PERCENT: f64 = 20.0;

impl ProviderSnapshot {
    pub fn worst_remaining_percent(&self) -> Option<f64> {
        self.windows
            .iter()
            .map(|w| w.remaining_percent())
            .fold(None, |acc: Option<f64>, r| {
                Some(acc.map_or(r, |a: f64| a.min(r)))
            })
    }

    pub fn is_critical(&self, threshold_remaining: f64) -> bool {
        matches!(self.status, SnapshotStatus::Ok)
            && self
                .worst_remaining_percent()
                .is_some_and(|r| r < threshold_remaining)
    }
}

// ---------------------------------------------------------------------------
// Secret vault abstraction (backend only; implementations must never expose
// secrets to the renderer or logs).
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub struct VaultError(pub String);

impl fmt::Display for VaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "secret vault error: {}", self.0)
    }
}
impl std::error::Error for VaultError {}

pub trait SecretStore: Send + Sync {
    fn get(&self, provider: ProviderId, account: &str) -> Result<Option<String>, VaultError>;
    fn set(&self, provider: ProviderId, account: &str, secret: &str) -> Result<(), VaultError>;
    fn delete(&self, provider: ProviderId, account: &str) -> Result<(), VaultError>;
}

/// In-memory store for tests and the offline demo. NOT for production secrets:
/// the Windows app uses the OS credential manager (keyring crate) instead.
#[derive(Default)]
pub struct MemorySecretStore {
    entries: Mutex<HashMap<(ProviderId, String), String>>,
}

impl SecretStore for MemorySecretStore {
    fn get(&self, provider: ProviderId, account: &str) -> Result<Option<String>, VaultError> {
        let map = self
            .entries
            .lock()
            .map_err(|_| VaultError("lock poisoned".into()))?;
        Ok(map.get(&(provider, account.to_string())).cloned())
    }

    fn set(&self, provider: ProviderId, account: &str, secret: &str) -> Result<(), VaultError> {
        let mut map = self
            .entries
            .lock()
            .map_err(|_| VaultError("lock poisoned".into()))?;
        map.insert((provider, account.to_string()), secret.to_string());
        Ok(())
    }

    fn delete(&self, provider: ProviderId, account: &str) -> Result<(), VaultError> {
        let mut map = self
            .entries
            .lock()
            .map_err(|_| VaultError("lock poisoned".into()))?;
        map.remove(&(provider, account.to_string()));
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Synthetic demo data (offline mode; clearly not live account data).
// ---------------------------------------------------------------------------

fn window(id: &str, label: &str, used: f64, now: i64, secs: u64) -> QuotaWindow {
    QuotaWindow {
        id: id.into(),
        label: label.into(),
        used_percent: used.clamp(0.0, 100.0),
        resets_at_unix: Some(now + secs as i64),
        window_seconds: Some(secs),
    }
}

pub fn demo_snapshots(now_unix: i64) -> Vec<ProviderSnapshot> {
    let mut snaps = vec![
        ProviderSnapshot {
            provider: ProviderId::Antigravity,
            plan: Some("Google AI Pro (demo)".into()),
            windows: vec![
                window("gemini-5h", "Gemini · 5h", 34.0, now_unix, 3 * 3600),
                window("gemini-7d", "Gemini · 7d", 58.0, now_unix, 4 * 86400),
                window("claude-gpt-5h", "Claude/GPT · 5h", 71.0, now_unix, 3600),
            ],
            balances: vec![],
            status: SnapshotStatus::Ok,
            fetched_at_unix: now_unix,
            stale: false,
            detail: None,
            detail_value: None,
        },
        ProviderSnapshot {
            provider: ProviderId::Claude,
            plan: Some("Claude Max (demo)".into()),
            windows: vec![
                window("5h", "5 hour", 42.0, now_unix, 2 * 3600),
                window("7d", "7 day", 63.0, now_unix, 3 * 86400),
            ],
            balances: vec![Balance {
                label: "balance.extraUsageLeft".into(),
                amount: 12.50,
                currency: "USD".into(),
            }],
            status: SnapshotStatus::Ok,
            fetched_at_unix: now_unix,
            stale: false,
            detail: None,
            detail_value: None,
        },
        ProviderSnapshot {
            provider: ProviderId::Codex,
            plan: Some("ChatGPT Plus (demo)".into()),
            windows: vec![
                window("5h", "5 hour", 18.0, now_unix, 4 * 3600),
                window("7d", "7 day", 27.0, now_unix, 5 * 86400),
            ],
            balances: vec![Balance {
                label: "balance.credits".into(),
                amount: 3.00,
                currency: "USD".into(),
            }],
            status: SnapshotStatus::Ok,
            fetched_at_unix: now_unix,
            stale: false,
            detail: None,
            detail_value: None,
        },
        ProviderSnapshot {
            provider: ProviderId::Kimi,
            plan: Some("Kimi Code (demo)".into()),
            windows: vec![
                window("5h", "5 hour", 85.0, now_unix, 1800),
                window("7d", "7 day", 46.0, now_unix, 2 * 86400),
            ],
            balances: vec![Balance {
                label: "balance.boosterWallet".into(),
                amount: 25.00,
                currency: "CNY".into(),
            }],
            status: SnapshotStatus::Ok,
            fetched_at_unix: now_unix,
            stale: false,
            detail: None,
            detail_value: None,
        },
    ];
    sort_snapshots(&mut snaps);
    snaps
}
