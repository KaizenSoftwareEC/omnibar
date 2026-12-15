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

/// Local Windows timezone offset (seconds east of UTC) at `unix`, including
/// DST, via `FileTimeToLocalFileTime`. Non-Windows dev builds default to UTC
/// unless `OMNIBAR_TZ_OFFSET_SECS` is set (used by tests).
pub fn local_utc_offset_secs(unix: i64) -> i32 {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
        let ticks = (unix as i128 + 11_644_473_600i128) * 10_000_000;
        if ticks < 0 || ticks > u64::MAX as i128 {
            return 0;
        }
        let ft = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut local_ft = FILETIME::default();
        if unsafe { FileTimeToLocalFileTime(&ft, &mut local_ft) }.is_err() {
            return 0;
        }
        let utc64 = ((ft.dwHighDateTime as u64) << 32) | u64::from(ft.dwLowDateTime);
        let loc64 = ((local_ft.dwHighDateTime as u64) << 32) | u64::from(local_ft.dwLowDateTime);
        return ((loc64 as i128 - utc64 as i128) / 10_000_000) as i32;
    }
    #[cfg(not(windows))]
    {
        let _ = unix;
        std::env::var("OMNIBAR_TZ_OFFSET_SECS")
            .ok()
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(0)
    }
}

/// Start of the current local day (00:00 Windows time) in unix ms.
pub fn local_day_start_ms(now_unix: i64) -> i64 {
    core::history::local_day_start_unix(now_unix, local_utc_offset_secs(now_unix)) * 1000
}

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

/// Latest 24h hourly + 7d daily OpenCode token series for one account.
pub fn opencode_usage_series(
    state: &AppState,
    account_id: &str,
) -> Option<core::connectors::opencode::OpenCodeUsageSeries> {
    state
        .opencode_series_cache
        .lock()
        .ok()
        .and_then(|c| c.get(account_id).cloned())
}
