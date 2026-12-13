//! Shared app state: OS-vault secret store, snapshot cache, pending logins.

use crate::pipeline::now_unix;
use crate::settings::AppSettings;
use core::history::{parse_history_lines, prune_old, upsert_sample, UsageSample};
use core::{ProviderId, ProviderSnapshot, SecretStore, VaultError};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const VAULT_SERVICE: &str = "OmniBar";

/// Windows Credential Manager backed secret store (macOS Keychain / Linux
/// secret-service on other platforms via the same keyring crate).
pub struct KeyringStore;

impl KeyringStore {
    fn entry(provider: ProviderId, account: &str) -> Result<keyring::Entry, VaultError> {
        keyring::Entry::new(VAULT_SERVICE, &format!("{}:{account}", provider.vault_id()))
            .map_err(|e| VaultError(e.to_string()))
    }
}

impl SecretStore for KeyringStore {
    fn get(&self, provider: ProviderId, account: &str) -> Result<Option<String>, VaultError> {
        match Self::entry(provider, account)?.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(VaultError(e.to_string())),
        }
    }

    fn set(&self, provider: ProviderId, account: &str, secret: &str) -> Result<(), VaultError> {
        Self::entry(provider, account)?
            .set_password(secret)
            .map_err(|e| VaultError(e.to_string()))
    }

    fn delete(&self, provider: ProviderId, account: &str) -> Result<(), VaultError> {
        match Self::entry(provider, account)?.delete_credential() {
            Ok(()) => Ok(()),
            Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(VaultError(e.to_string())),
        }
    }
}

pub struct AppState {
    pub store: KeyringStore,
    /// Last-known-good snapshot per provider, shown stale on refresh failure.
    pub cache: Mutex<HashMap<(ProviderId, String), ProviderSnapshot>>,
    pub settings: Mutex<AppSettings>,
    pub settings_path: Mutex<Option<PathBuf>>,
    pub history: Mutex<Vec<UsageSample>>,
    pub history_path: Mutex<Option<PathBuf>>,
    /// In-flight browser login flows, keyed by provider.
    pub pending_auth: Mutex<HashMap<(ProviderId, String), PendingAuth>>,
}

#[derive(Debug, Clone)]
pub struct PendingAuth {
    pub verifier: Option<String>,
    pub state: Option<String>,
    pub device_code: Option<String>,
    /// pending | complete | failed:<reason>
    pub status: String,
}

/// Record one sanitized sample per window from a successful refresh.
/// History is the data source for trend/daily charts (no CLI logs involved).
pub(crate) fn record_samples(state: &AppState, snap: &ProviderSnapshot) {
    const RETENTION_SECS: i64 = 30 * 86_400;
    let now = now_unix();
    let mut lines: Vec<String> = Vec::new();
    {
        let mut hist = match state.history.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        for w in &snap.windows {
            let sample = UsageSample {
                provider: snap.provider,
                account_id: snap.account_id.clone(),
                window_id: w.id.clone(),
                window_label: w.label.clone(),
                used_percent: w.used_percent,
                sampled_at_unix: now,
            };
            if let Ok(line) = serde_json::to_string(&sample) {
                lines.push(line);
            }
            upsert_sample(&mut hist, sample);
        }
        prune_old(&mut hist, now, RETENTION_SECS);
    }
    if lines.is_empty() {
        return;
    }
    let path = state.history_path.lock().ok().and_then(|p| p.clone());
    if let Some(path) = path {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut body = lines.join("\n");
        body.push('\n');
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            use std::io::Write as _;
            let _ = f.write_all(body.as_bytes());
        }
    }
}

/// Whether a non-empty credential entry exists for an account. Shared
/// by implicit-default resolution and expiry reporting so the two paths
/// always agree on whether an account is present.
pub(crate) fn has_stored_credential(
    state: &AppState,
    provider: ProviderId,
    account_id: &str,
) -> bool {
    state
        .store
        .get(provider, account_id)
        .ok()
        .flatten()
        .is_some_and(|s| !s.trim().is_empty())
}

/// Absolute credential expiry per provider (metadata only — the secret
/// itself never leaves the vault). Providers with pasted keys, no credential,
/// or legacy vault entries without a stamped expiry report `None`.
pub fn credential_expiries(state: &AppState) -> HashMap<(ProviderId, String), Option<i64>> {
    let settings = crate::settings::current_settings(state);
    let mut out = HashMap::new();
    for p in ProviderId::all_ordered() {
        let has_default = has_stored_credential(state, p, "default");
        for (account_id, _label) in settings.resolved_accounts(p, has_default) {
            // Accounts with a refresh token renew silently (Kimi access
            // tokens live ~15 min), so warning on access-token expiry
            // would spam on every rotation. Only warn when there is no
            // refresh token to renew with.
            let exp = load_stored_credential(state, p, &account_id).and_then(|c| {
                if c.refresh_token.is_some() {
                    None
                } else {
                    c.expires_at_unix
                }
            });
            out.insert((p, account_id), exp);
        }
    }
    out
}

/// Load a provider's stored credential, transparently handling the
/// split-entry layout used when the combined token JSON exceeds the
/// Windows credential size limit (see `http::token_storage_parts`).
pub fn load_stored_credential(
    state: &AppState,
    provider: ProviderId,
    account_id: &str,
) -> Option<core::auth::StoredCredential> {
    let default_entry = state
        .store
        .get(provider, account_id)
        .ok()
        .flatten()
        .filter(|s| !s.trim().is_empty())?;
    if let Ok(Some(refresh_entry)) = state.store.get(provider, &format!("{account_id}:refresh")) {
        if let Some(split) = crate::http::parse_split_credential(&default_entry, &refresh_entry) {
            return Some(split);
        }
    }
    Some(core::auth::parse_stored_secret(&default_entry))
}

impl AppState {
    /// Empty state; call [`AppState::load_from_config_dir`] once the OS
    /// config dir is known (called once at startup).
    pub fn new() -> Self {
        Self {
            store: KeyringStore,
            cache: Mutex::new(HashMap::new()),
            settings: Mutex::new(AppSettings::default()),
            settings_path: Mutex::new(None),
            history: Mutex::new(Vec::new()),
            history_path: Mutex::new(None),
            pending_auth: Mutex::new(HashMap::new()),
        }
    }

    /// Point settings/history at `<dir>/settings.json` + `history.jsonl`
    /// and load both. Files written by previous installs are reused as-is.
    pub fn load_from_config_dir(&self, dir: &Path) {
        let settings_path = dir.join("settings.json");
        if let Ok(mut slot) = self.settings_path.lock() {
            *slot = Some(settings_path.clone());
        }
        if let Ok(mut slot) = self.settings.lock() {
            *slot = AppSettings::load(&settings_path);
        }
        let history_path = dir.join("history.jsonl");
        if let Ok(mut slot) = self.history_path.lock() {
            *slot = Some(history_path.clone());
        }
        if let Ok(mut slot) = self.history.lock() {
            let content = std::fs::read_to_string(&history_path).unwrap_or_default();
            *slot = parse_history_lines(&content);
            prune_old(&mut slot, now_unix(), 30 * 86_400);
        }
    }
}
