//! OmniBar core: sanitized provider snapshots only. Secrets never appear in
//! these types; they live behind [`SecretStore`] in the backend and are never
//! returned to the UI.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub mod alerts;
pub mod auth;
pub mod connectors;
pub mod history;
pub mod pace;
pub mod providers;
pub mod updates;
use std::fmt;
use std::sync::Mutex;

/// How a provider obtains its credentials (S2): `Remote` providers log in
/// directly against their cloud API; `Local` providers import credentials
/// from AI tools installed on the user's machine (Windows or WSL).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    Remote,
    Local,
}

/// AI plan providers supported by OmniBar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderId {
    Antigravity,
    Claude,
    Codex,
    Kimi,
    OpenCode,
}

impl ProviderId {
    /// All providers in display order: alphabetical by display name (S1).
    pub fn all_ordered() -> [ProviderId; 5] {
        let mut all = [
            ProviderId::Antigravity,
            ProviderId::Claude,
            ProviderId::Codex,
            ProviderId::Kimi,
            ProviderId::OpenCode,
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
            ProviderId::OpenCode => "OpenCode",
        }
    }

    pub fn kind(&self) -> ProviderKind {
        match self {
            ProviderId::Antigravity | ProviderId::Claude | ProviderId::Codex | ProviderId::Kimi => {
                ProviderKind::Remote
            }
            ProviderId::OpenCode => ProviderKind::Local,
        }
    }

    /// Stable id used in the OS credential vault (never shown to the user).
    pub fn vault_id(&self) -> &'static str {
        match self {
            ProviderId::Antigravity => "antigravity",
            ProviderId::Claude => "claude",
            ProviderId::Codex => "codex",
            ProviderId::Kimi => "kimi",
            ProviderId::OpenCode => "opencode",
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

pub(crate) fn default_account_id() -> String {
    "default".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderSnapshot {
    pub provider: ProviderId,
    /// Account identity within the provider ("default" for the legacy
    /// single credential; pre-multi-account snapshots deserialize as such).
    #[serde(default = "default_account_id")]
    pub account_id: String,
    /// Optional user label for the account (from the settings registry).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_label: Option<String>,
    /// How the credential authenticates: "oauth" (refreshable token set)
    /// or "key" (pasted raw key). None when unknown/not configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_method: Option<String>,
    pub plan: Option<String>,
    pub windows: Vec<QuotaWindow>,
    pub balances: Vec<Balance>,
    pub status: SnapshotStatus,
    pub fetched_at_unix: i64,
    /// True when this is last-known-good data shown after a failed refresh.
    pub stale: bool,
    /// i18n key (e.g. "detail.loginClaude") OR sanitized fallback text when the
    /// key is not in the locale dictionary. Never secrets or raw bodies.
    /// The UI translates known keys; see crates/gpui/locales/*.json.
    pub detail: Option<String>,
    /// Optional numeric interpolation value for `detail` (HTTP code, counts…).
    pub detail_value: Option<i64>,
}

impl ProviderSnapshot {
    pub fn sort_key(&self) -> &'static str {
        self.provider.display_name()
    }
}

/// Sort snapshots by provider display name (alphabetical, S1). The sort
/// is stable: within a provider, the incoming order is the resolved
/// registry order (implicit `default` first when unregistered, then
/// registry order), and that order — not label-alphabetical order — is
/// the display order for multiple accounts of one provider.
pub fn sort_snapshots(snaps: &mut [ProviderSnapshot]) {
    snaps.sort_by(|a, b| a.provider.display_name().cmp(b.provider.display_name()));
}

/// Stable-sort snapshots by an explicit global account order
/// (`(provider, account_id)` keys, e.g. the service registry order).
/// Snapshots absent from the order keep their relative position after
/// all ordered ones. This is what lets a settings reorder reflect in
/// already-open surfaces immediately, without a refetch.
pub fn sort_snapshots_by_order(snaps: &mut [ProviderSnapshot], order: &[(ProviderId, String)]) {
    let index: std::collections::HashMap<(ProviderId, String), usize> = order
        .iter()
        .enumerate()
        .map(|(i, key)| (key.clone(), i))
        .collect();
    snaps.sort_by_cached_key(|s| {
        index
            .get(&(s.provider, s.account_id.clone()))
            .copied()
            .unwrap_or(usize::MAX)
    });
}

/// Snapshots a panel surface may show: only providers the user configured
/// (`auth_required` dropped — a provider whose credential expired stays so
/// its session-expired state is visible). Input order is preserved: the
/// service emits snapshots in registry (user) order, which is the display
/// order for every panel surface (panel and widget) across providers.
pub fn configured_panel_snapshots(snaps: &[ProviderSnapshot]) -> Vec<ProviderSnapshot> {
    snaps
        .iter()
        .filter(|s| !matches!(s.status, SnapshotStatus::AuthRequired))
        .cloned()
        .collect()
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
// secrets to the UI or logs).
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

/// In-memory store for tests. NOT for production secrets:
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
