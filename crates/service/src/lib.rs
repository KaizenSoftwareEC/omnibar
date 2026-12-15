//! OmniBar platform-agnostic backend service.
//!
//! Settings persistence, OS-vault secret store, provider fetch/resolve
//! pipeline, token refresh, usage history and the OAuth/device login
//! flows. The GPUI shell is the only consumer: all views read sanitized
//! snapshots from this service in-process.
//!
//! Security model: secrets live in the OS credential vault behind
//! `SecretStore`, snapshots handed out are sanitized
//! (`ProviderSnapshot`), and nothing secret is logged or serialized.

mod connectors;
mod fonts;
mod http;
mod login;
mod pipeline;
mod settings;
mod state;

pub use connectors::opencode::{
    add_opencode_environment, discover_opencode_environments, OpenCodeEnvironmentInfo,
};
pub use fonts::list_fonts;
pub use http::{
    account_slot_available, download_update_installer, fetch_latest_release_state,
    fetch_latest_update, launch_installer, store_tokens_for, LatestReleaseState, UpdateInfo,
};
pub use login::{
    auth_login_status, cancel_login, complete_claude_login, start_antigravity_login,
    start_claude_login, start_codex_login, start_kimi_login, KimiStartInfo,
};
pub use pipeline::{compute_snapshots, compute_snapshots_fresh, now_unix};
pub use settings::{
    canonical_hotkey_combo, current_settings, current_theme_id, import_settings, local_account_key,
    settings_update, settings_version, AccountMeta, AppSettings, LocalAccountSource,
    ProviderAlertSetting, SettingsPatch, StoredUpdate, WidgetLayer, MAX_ACCOUNTS_PER_PROVIDER,
    REFRESH_INTERVAL_CHOICES,
};
pub use state::{credential_expiries, AppState, PendingAuth};

/// Latest 7-day per-model token shares for one OpenCode account (in-memory
/// cache populated on each successful local refresh).
pub fn opencode_model_breakdown(
    state: &AppState,
    account_id: &str,
) -> Vec<core::connectors::opencode::OpenCodeModelShare> {
    state
        .opencode_model_cache
        .lock()
        .ok()
        .and_then(|c| c.get(account_id).cloned())
        .unwrap_or_default()
}
