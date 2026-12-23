//! Shared app state: OS-vault secret store, snapshot cache, pending logins.

use crate::pipeline::now_unix;
use crate::settings::AppSettings;
use core::history::{parse_history_lines, prune_old, upsert_sample, UsageSample};
use core::{ProviderId, ProviderSnapshot, SecretStore, VaultError};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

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
    /// Monotonic counter bumped on every accepted settings change, so
    /// pollers (global hotkeys) can skip re-reading/cloning the whole
    /// settings struct when nothing changed.
    pub settings_version: Mutex<u64>,
    pub settings_path: Mutex<Option<PathBuf>>,
    pub history: Mutex<Vec<UsageSample>>,
    pub history_path: Mutex<Option<PathBuf>>,
    /// In-flight browser login flows, keyed by provider.
    pub pending_auth: Mutex<HashMap<(ProviderId, String), PendingAuth>>,
    /// Serializes snapshot fetches across every caller surface (panel,
    /// widget, settings, scheduler, tray) so simultaneous refreshes run
    /// one network pass instead of several (single-flight).
    pub fetch_lock: tokio::sync::Mutex<()>,
    /// Last completed fetch + its snapshots, for the short coalescing
    /// window: a second caller right behind the first reuses this instead
    /// of re-reading the vault and re-hitting every provider.
    pub fetch_cache: Mutex<Option<(std::time::Instant, Arc<Vec<ProviderSnapshot>>)>>,
    /// Cached credential expiries with the unix time they were computed at.
    /// The 60 s alert tick would otherwise re-read the OS vault for every
    /// account every minute; entries refresh on TTL expiry or when tokens
    /// are stored.
    pub expiry_cache: Mutex<Option<(i64, HashMap<(ProviderId, String), Option<i64>>)>>,
    /// Antigravity plan labels by account_id with fetch instant: the
    /// loadCodeAssist call would otherwise double every Antigravity
    /// refresh for a label that changes on plan upgrades only.
    pub plan_cache: Mutex<HashMap<String, (std::time::Instant, String)>>,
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
            // Skip the disk append when the 1-minute dedupe collapses this
            // into the previous sample with the same percentage: the file
            // would only gain a line the startup parse collapses anyway.
            // A changed percentage still appends so a restart keeps the
            // newest value.
            let collapsed_same = hist
                .iter()
                .rev()
                .find(|s| {
                    s.provider == sample.provider
                        && s.account_id == sample.account_id
                        && s.window_id == sample.window_id
                        && sample.sampled_at_unix - s.sampled_at_unix < 60
                })
                .is_some_and(|s| s.used_percent == sample.used_percent);
            let inserted = upsert_sample(&mut hist, sample.clone());
            if inserted || !collapsed_same {
                if let Ok(line) = serde_json::to_string(&sample) {
                    lines.push(line);
                }
            }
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

/// Serialize samples to the on-disk JSONL body (one line per sample).
fn history_body(samples: &[UsageSample]) -> String {
    let mut body = String::new();
    for s in samples {
        if let Ok(line) = serde_json::to_string(s) {
            body.push_str(&line);
            body.push('\n');
        }
    }
    body
}

/// True when the pruned samples serialize to less than 80% of the original
/// file bytes (expired/collapsed lines are more than 20% dead weight).
fn history_needs_compaction(original_bytes: usize, kept: &[UsageSample]) -> bool {
    if original_bytes == 0 {
        return false;
    }
    history_body(kept).len() * 100 < original_bytes * 80
}

/// Replace the history file atomically (temp file + rename) so a crash
/// mid-rewrite cannot lose the retained samples.
fn rewrite_history_file(path: &Path, samples: &[UsageSample]) -> std::io::Result<()> {
    let mut tmp_os = path.as_os_str().to_owned();
    tmp_os.push(".tmp");
    let tmp_path = PathBuf::from(tmp_os);
    std::fs::write(&tmp_path, history_body(samples))?;
    std::fs::rename(&tmp_path, path)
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
/// How long a cached credential-expiry map stays valid. The alert tick
/// runs every minute; the vault reads behind this map are the expensive
/// part, and the 7-day warning horizon makes a few minutes of staleness
/// irrelevant. Storing new tokens invalidates the cache immediately.
pub const EXPIRY_CACHE_TTL_SECS: i64 = 300;

pub fn credential_expiries(state: &AppState) -> HashMap<(ProviderId, String), Option<i64>> {
    let now = now_unix();
    if let Ok(slot) = state.expiry_cache.lock() {
        if let Some((computed_at, cached)) = slot.as_ref() {
            if now - *computed_at < EXPIRY_CACHE_TTL_SECS {
                return cached.clone();
            }
        }
    }
    let computed = credential_expiries_uncached(state);
    if let Ok(mut slot) = state.expiry_cache.lock() {
        *slot = Some((now, computed.clone()));
    }
    computed
}

fn credential_expiries_uncached(state: &AppState) -> HashMap<(ProviderId, String), Option<i64>> {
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
            settings_version: Mutex::new(0),
            settings_path: Mutex::new(None),
            history: Mutex::new(Vec::new()),
            history_path: Mutex::new(None),
            pending_auth: Mutex::new(HashMap::new()),
            fetch_lock: tokio::sync::Mutex::new(()),
            fetch_cache: Mutex::new(None),
            expiry_cache: Mutex::new(None),
            plan_cache: Mutex::new(HashMap::new()),
        }
    }

    /// Instant the last snapshot fetch completed, if any. The periodic
    /// scheduler consults this so a manual/tray refresh counts toward
    /// due-ness and the next periodic fetch does not fire seconds later.
    pub fn last_fetch_instant(&self) -> Option<std::time::Instant> {
        self.fetch_cache
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(|(at, _)| *at))
    }

    /// Drop the cached credential expiries (called whenever tokens are
    /// stored, so a fresh login's expiry is picked up right away).
    pub fn invalidate_expiry_cache(&self) {
        if let Ok(mut slot) = self.expiry_cache.lock() {
            *slot = None;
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
        let mut original_len = 0usize;
        let mut kept: Vec<UsageSample> = Vec::new();
        if let Ok(mut slot) = self.history.lock() {
            let content = std::fs::read_to_string(&history_path).unwrap_or_default();
            original_len = content.len();
            *slot = parse_history_lines(&content);
            prune_old(&mut slot, now_unix(), 30 * 86_400);
            kept = (*slot).clone();
        }
        // Pruning above only shrinks memory; compact the append-only file
        // when expired/collapsed lines exceed 20% of it, or startup reads
        // would keep re-parsing dead lines forever.
        if history_needs_compaction(original_len, &kept) {
            let _ = rewrite_history_file(&history_path, &kept);
        }
        // Seed last-known-good snapshots from persisted history so the
        // panel/widget show the user's providers immediately at launch
        // (marked stale, resets unknown) instead of empty surfaces
        // until the first network fetch completes (~seconds).
        {
            let settings = match self.settings.lock() {
                Ok(g) => g.clone(),
                Err(_) => return,
            };
            let resolved =
                settings.resolved_accounts_global(&|p| has_stored_credential(self, p, "default"));
            let resolved_set: HashSet<(ProviderId, String)> =
                resolved.iter().map(|(p, id, _)| (*p, id.clone())).collect();
            let labels: HashMap<(ProviderId, String), Option<String>> = resolved
                .into_iter()
                .map(|(p, id, label)| ((p, id), label))
                .collect();
            let now = now_unix();
            let hist = match self.history.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            let mut latest: HashMap<(ProviderId, String, String), &UsageSample> = HashMap::new();
            for s in hist.iter() {
                let key = (s.provider, s.account_id.clone(), s.window_id.clone());
                match latest.get(&key) {
                    Some(prev) if prev.sampled_at_unix >= s.sampled_at_unix => {}
                    _ => {
                        latest.insert(key, s);
                    }
                }
            }
            let mut snaps: HashMap<(ProviderId, String), ProviderSnapshot> = HashMap::new();
            for ((provider, account_id, _wid), sample) in &latest {
                if !resolved_set.contains(&(*provider, account_id.clone())) {
                    continue;
                }
                if now - sample.sampled_at_unix > 7 * 86_400 {
                    continue;
                }
                let entry = snaps
                    .entry((*provider, account_id.clone()))
                    .or_insert_with(|| ProviderSnapshot {
                        provider: *provider,
                        account_id: account_id.clone(),
                        account_label: labels
                            .get(&(*provider, account_id.clone()))
                            .cloned()
                            .flatten(),
                        auth_method: None,
                        plan: None,
                        status: core::SnapshotStatus::Ok,
                        windows: Vec::new(),
                        balances: Vec::new(),
                        fetched_at_unix: sample.sampled_at_unix,
                        stale: true,
                        detail: None,
                        detail_value: None,
                    });
                entry.fetched_at_unix = entry.fetched_at_unix.max(sample.sampled_at_unix);
                entry.windows.push(core::QuotaWindow {
                    id: sample.window_id.clone(),
                    label: sample.window_label.clone(),
                    used_percent: sample.used_percent,
                    resets_at_unix: None,
                    window_seconds: None,
                });
            }
            for snap in snaps.values_mut() {
                // Stale/history rebuilds lose window_seconds, so rank by
                // id+label text: weekly (7d) first, then 5h/session, within
                // the same model group — the alphabetical id sort put "5h"
                // above "7d", undoing the parser's weekly-first order.
                fn rank(w: &core::QuotaWindow) -> (String, u8, String) {
                    let group =
                        w.id.split_once(':')
                            .map(|(g, _)| g.trim().to_string())
                            .unwrap_or_default();
                    let text = format!("{} {}", w.id, w.label).to_ascii_lowercase();
                    let kind = if text.contains("7d")
                        || text.contains("week")
                        || text.contains("7 day")
                        || text.contains("secondary")
                    {
                        0
                    } else if text.contains("5h")
                        || text.contains("session")
                        || text.contains("5 hour")
                        || text.contains("primary")
                    {
                        1
                    } else {
                        2
                    };
                    (group, kind, w.id.clone())
                }
                snap.windows.sort_by(|a, b| rank(a).cmp(&rank(b)));
            }
            if let Ok(mut cache) = self.cache.lock() {
                for (k, v) in snaps {
                    cache.insert(k, v);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_seeds_cache_from_persisted_history() {
        let dir = std::env::temp_dir().join(format!(
            "omnibar-seed-test-{}-{}",
            std::process::id(),
            now_unix()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let now = now_unix();
        let settings = AppSettings {
            provider_accounts: vec![
                crate::settings::AccountMeta {
                    provider: "kimi".to_string(),
                    id: "default".to_string(),
                    label: None,
                    widget_hidden: false,
                },
                crate::settings::AccountMeta {
                    provider: "antigravity".to_string(),
                    id: "acc-1".to_string(),
                    label: Some("Salema".to_string()),
                    widget_hidden: false,
                },
            ],
            ..Default::default()
        };
        std::fs::write(
            dir.join("settings.json"),
            serde_json::to_string(&settings).unwrap(),
        )
        .unwrap();
        let mut lines = String::new();
        let mut push = |provider: &str, account: &str, window: &str, used: f64, at: i64| {
            lines.push_str(
                &serde_json::json!({"provider":provider,"account_id":account,"window_id":window,"window_label":"window.5h","used_percent":used,"sampled_at_unix":at})
                    .to_string(),
            );
            lines.push('\n');
        };
        push("kimi", "default", "usage", 100.0, now - 3600);
        push("kimi", "default", "usage", 42.0, now - 60);
        push("kimi", "gone", "usage", 10.0, now - 30);
        push(
            "antigravity",
            "acc-1",
            "Gemini Models:gemini-5h",
            25.0,
            now - 120,
        );
        std::fs::write(dir.join("history.jsonl"), lines).unwrap();
        let state = AppState::new();
        state.load_from_config_dir(&dir);
        let cache = state.cache.lock().unwrap();
        let kimi = cache
            .get(&(ProviderId::Kimi, "default".to_string()))
            .expect("seeded kimi");
        assert!(kimi.stale);
        assert_eq!(kimi.windows.len(), 1);
        assert_eq!(kimi.windows[0].used_percent, 42.0); // latest sample wins
        let ag = cache
            .get(&(ProviderId::Antigravity, "acc-1".to_string()))
            .expect("seeded antigravity");
        assert_eq!(ag.account_label.as_deref(), Some("Salema"));
        assert!(!cache.contains_key(&(ProviderId::Kimi, "gone".to_string())));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_from_config_dir_drops_legacy_local_provider_data() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "omnibar-legacy-local-test-{}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("settings.json"),
            r#"{
                "language": "es",
                "local_accounts": {"opencode:acc-1": {"connector": "opencode", "environment": "windows"}},
                "provider_accounts": [
                    {"provider": "opencode", "id": "acc-1"},
                    {"provider": "kimi", "id": "default", "label": "Personal"}
                ]
            }"#,
        )
        .unwrap();
        let now = now_unix();
        let mut lines = String::new();
        for (provider, account, used) in [("opencode", "acc-1", 33.0), ("kimi", "default", 12.5)] {
            lines.push_str(
                &serde_json::json!({"provider":provider,"account_id":account,"window_id":"5h","window_label":"window.5h","used_percent":used,"sampled_at_unix":now})
                    .to_string(),
            );
            lines.push('\n');
        }
        std::fs::write(dir.join("history.jsonl"), lines).unwrap();

        let state = AppState::new();
        state.load_from_config_dir(&dir);
        {
            let settings = state.settings.lock().unwrap();
            assert_eq!(settings.language, "es");
            assert_eq!(settings.provider_accounts.len(), 1);
            assert_eq!(settings.provider_accounts[0].provider, "kimi");
            assert_eq!(
                settings.provider_accounts[0].label.as_deref(),
                Some("Personal")
            );
        }
        {
            let history = state.history.lock().unwrap();
            assert_eq!(history.len(), 1);
            assert_eq!(history[0].provider, ProviderId::Kimi);
        }
        crate::settings::settings_update(
            &state,
            crate::settings::SettingsPatch {
                language: Some("en".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        let on_disk = std::fs::read_to_string(dir.join("settings.json")).unwrap();
        assert!(!on_disk.contains("local_accounts"));
        assert!(!on_disk.contains("opencode"));
        assert!(on_disk.contains("kimi"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn credential_expiries_serves_fresh_cache_without_vault_reads() {
        let state = AppState::new();
        let sentinel: HashMap<(ProviderId, String), Option<i64>> =
            HashMap::from([((ProviderId::Kimi, "default".to_string()), Some(42))]);
        // Fresh cache entry: served as-is (no recompute can produce 42).
        *state.expiry_cache.lock().unwrap() = Some((now_unix() - 10, sentinel.clone()));
        assert_eq!(credential_expiries(&state), sentinel);
        // Stale entry: recomputed (the vault-less state reports no expiry).
        *state.expiry_cache.lock().unwrap() =
            Some((now_unix() - EXPIRY_CACHE_TTL_SECS - 1, sentinel.clone()));
        let recomputed = credential_expiries(&state);
        assert_ne!(recomputed, sentinel);
        // Invalidation forces a recompute on the next read.
        state.invalidate_expiry_cache();
        assert!(state.expiry_cache.lock().unwrap().is_none());
        let _ = credential_expiries(&state);
        assert!(state.expiry_cache.lock().unwrap().is_some());
    }

    #[test]
    fn record_samples_skips_append_for_collapsed_same_percent() {
        let dir = std::env::temp_dir().join(format!(
            "omnibar-perf-test-{}-{}",
            std::process::id(),
            now_unix()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = AppState::new();
        let path = dir.join("history.jsonl");
        *state.history_path.lock().unwrap() = Some(path.clone());
        let snap = core::ProviderSnapshot {
            provider: ProviderId::Kimi,
            account_id: "default".to_string(),
            account_label: None,
            auth_method: None,
            plan: None,
            status: core::SnapshotStatus::Ok,
            windows: vec![core::QuotaWindow {
                id: "5h".to_string(),
                label: "window.5h".to_string(),
                used_percent: 25.0,
                resets_at_unix: None,
                window_seconds: None,
            }],
            balances: Vec::new(),
            fetched_at_unix: now_unix(),
            stale: false,
            detail: None,
            detail_value: None,
        };
        record_samples(&state, &snap);
        // Second sample within the same minute with the same percent must
        // not append another line.
        record_samples(&state, &snap);
        let content = std::fs::read_to_string(&path).unwrap();
        assert_eq!(content.lines().count(), 1, "content: {content}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_compacts_history_file_when_pruned_content_shrinks_it() {
        let dir = std::env::temp_dir().join(format!(
            "omnibar-compact-test-{}-{}",
            std::process::id(),
            now_unix()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let now = now_unix();
        let old_at = now - 40 * 86_400;
        let mut lines = String::new();
        let mut push = |used: f64, at: i64| {
            lines.push_str(
                &serde_json::json!({"provider":"kimi","account_id":"default","window_id":"5h","window_label":"window.5h","used_percent":used,"sampled_at_unix":at})
                    .to_string(),
            );
            lines.push('\n');
        };
        push(99.0, old_at); // pruned by 30-day retention
        push(10.0, now - 300);
        push(12.0, now - 241); // collapses into previous (<60s apart)
        push(44.0, now - 120);
        std::fs::write(dir.join("history.jsonl"), &lines).unwrap();

        let state = AppState::new();
        state.load_from_config_dir(&dir);

        let in_memory = state.history.lock().unwrap().clone();
        assert_eq!(in_memory.len(), 2);
        let content = std::fs::read_to_string(dir.join("history.jsonl")).unwrap();
        assert!(
            !content.contains(&old_at.to_string()),
            "expired sample must be compacted away: {content}"
        );
        assert_eq!(parse_history_lines(&content).len(), 2);
        assert!(!dir.join("history.jsonl.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_keeps_fresh_history_file_untouched() {
        let dir = std::env::temp_dir().join(format!(
            "omnibar-keep-test-{}-{}",
            std::process::id(),
            now_unix()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let now = now_unix();
        let mut lines = String::new();
        for (used, at) in [(10.0, now - 180), (44.0, now - 60)] {
            lines.push_str(
                &serde_json::json!({"provider":"kimi","account_id":"default","window_id":"5h","window_label":"window.5h","used_percent":used,"sampled_at_unix":at})
                    .to_string(),
            );
            lines.push('\n');
        }
        std::fs::write(dir.join("history.jsonl"), &lines).unwrap();

        let state = AppState::new();
        state.load_from_config_dir(&dir);

        assert_eq!(
            std::fs::read_to_string(dir.join("history.jsonl")).unwrap(),
            lines
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_compaction_threshold_is_twenty_percent_dead() {
        let sample = |used: f64, at: i64| UsageSample {
            provider: ProviderId::Kimi,
            account_id: "default".to_string(),
            window_id: "5h".to_string(),
            window_label: "window.5h".to_string(),
            used_percent: used,
            sampled_at_unix: at,
        };
        let kept = vec![sample(10.0, 100_000), sample(44.0, 100_200)];
        let kept_len = history_body(&kept).len();
        assert!(!history_needs_compaction(kept_len, &kept));
        assert!(history_needs_compaction(kept_len * 2, &kept));
        assert!(!history_needs_compaction(0, &kept));
    }
}
