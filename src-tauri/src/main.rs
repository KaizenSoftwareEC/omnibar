//! OmniBar Windows tray app backend.
//!
//! Security model: the Rust backend owns ALL secrets (OS Credential Manager
//! via the `keyring` crate) and ALL network requests. The React renderer only
//! receives sanitized [`ProviderSnapshot`]s — secrets are never sent to the
//! frontend, logged, or included in error messages.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use omnibar_core::history::{parse_history_lines, prune_old, upsert_sample, UsageSample};
use omnibar_core::providers::{
    parse_antigravity_quota, parse_claude_usage, parse_codex_usage, parse_kimi_usage,
};
use omnibar_core::{
    sort_snapshots, ProviderId, ProviderSnapshot, SecretStore, SnapshotStatus, VaultError,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const VAULT_SERVICE: &str = "OmniBar";

/// User configuration persisted next to the app (`settings.json` in the OS
/// config dir). The frontend mirrors language/theme from here so the tray
/// menu, widget and panel always agree.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// "en" | "es"
    pub language: String,
    /// glass | eva | terminal | vapor | paper
    pub theme: String,
    pub refresh_interval_minutes: u64,
    pub alert_threshold_percent: f64,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: "en".into(),
            theme: "glass".into(),
            refresh_interval_minutes: 5,
            alert_threshold_percent: 20.0,
        }
    }
}

impl AppSettings {
    fn normalized(mut self) -> Self {
        if !matches!(self.language.as_str(), "en" | "es") {
            self.language = "en".into();
        }
        if !matches!(
            self.theme.as_str(),
            "glass" | "eva" | "terminal" | "vapor" | "paper"
        ) {
            self.theme = "glass".into();
        }
        self.refresh_interval_minutes = self.refresh_interval_minutes.clamp(1, 1440);
        if !self.alert_threshold_percent.is_finite() {
            self.alert_threshold_percent = 20.0;
        }
        self.alert_threshold_percent = self.alert_threshold_percent.clamp(0.0, 100.0);
        self
    }

    fn load(path: &PathBuf) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<AppSettings>(&s).ok())
            .unwrap_or_default()
            .normalized()
    }

    fn save(&self, path: &PathBuf) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let body = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, body).map_err(|e| e.to_string())
    }
}

/// Localized tray strings. The renderer owns the full dictionaries in
/// src/locales/*.json; the tray only needs these four labels + tooltip.
fn tray_labels(
    lang: &str,
) -> (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    match lang {
        "es" => (
            "Actualizar cuotas",
            "Configuración",
            "Alternar widget flotante",
            "Iniciar con Windows",
            "Salir de OmniBar",
            "OmniBar — cuotas de planes de IA",
        ),
        _ => (
            "Refresh quotas",
            "Settings",
            "Toggle floating widget",
            "Start with Windows",
            "Quit OmniBar",
            "OmniBar — AI plan quotas",
        ),
    }
}

fn tray_menu(
    app: &tauri::AppHandle,
    lang: &str,
) -> Result<tauri::menu::Menu<tauri::Wry>, Box<dyn std::error::Error>> {
    use tauri::menu::{Menu, MenuItem};
    let (refresh, settings, widget, autostart, quit, _) = tray_labels(lang);
    let refresh_item = MenuItem::with_id(app, "refresh", refresh, true, None::<&str>)?;
    let settings_item = MenuItem::with_id(app, "settings", settings, true, None::<&str>)?;
    let widget_item = MenuItem::with_id(app, "widget", widget, true, None::<&str>)?;
    let autostart_item = MenuItem::with_id(app, "autostart", autostart, true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", quit, true, None::<&str>)?;
    Ok(Menu::with_items(
        app,
        &[
            &refresh_item,
            &settings_item,
            &widget_item,
            &autostart_item,
            &quit_item,
        ],
    )?)
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Windows Credential Manager backed secret store (macOS Keychain / Linux
/// secret-service on other platforms via the same keyring crate).
struct KeyringStore;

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

struct AppState {
    store: KeyringStore,
    /// Last-known-good snapshot per provider, shown stale on refresh failure.
    cache: Mutex<HashMap<ProviderId, ProviderSnapshot>>,
    settings: Mutex<AppSettings>,
    settings_path: Mutex<Option<PathBuf>>,
    history: Mutex<Vec<UsageSample>>,
    history_path: Mutex<Option<PathBuf>>,
}

/// Record one sanitized sample per window from a successful refresh.
/// History is the data source for trend/daily charts (no CLI logs involved).
fn record_samples(state: &AppState, snap: &ProviderSnapshot) {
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

fn current_settings(state: &AppState) -> AppSettings {
    state.settings.lock().map(|s| s.clone()).unwrap_or_default()
}

fn persist_settings(state: &AppState, settings: &AppSettings) -> Result<(), String> {
    let path = state.settings_path.lock().ok().and_then(|p| p.clone());
    match path {
        Some(p) => settings.save(&p),
        None => Ok(()), // setup() has not resolved the config dir yet
    }
}

fn empty_snapshot(provider: ProviderId, status: SnapshotStatus, detail: &str) -> ProviderSnapshot {
    ProviderSnapshot {
        provider,
        plan: None,
        windows: Vec::new(),
        balances: Vec::new(),
        status,
        fetched_at_unix: now_unix(),
        stale: false,
        detail: Some(detail.to_string()),
        detail_value: None,
    }
}

/// Returns an i18n key (renderer translates it via src/locales/*.json).
fn login_hint(provider: ProviderId) -> &'static str {
    match provider {
        ProviderId::Claude => "detail.loginClaude",
        ProviderId::Codex => "detail.loginCodex",
        ProviderId::Kimi => "detail.loginKimi",
        ProviderId::Antigravity => "detail.loginAntigravity",
    }
}

#[derive(Debug)]
enum FetchError {
    AuthExpired,
    RateLimited(Option<u64>),
    /// (i18n key, optional interpolation value) — never token/response body.
    Unavailable(&'static str, Option<i64>),
}

async fn fetch_live(
    client: &reqwest::Client,
    provider: ProviderId,
    token: &str,
) -> Result<ProviderSnapshot, FetchError> {
    let now = now_unix();
    let (status_code, retry_after, body): (u16, Option<u64>, Value) = match provider {
        ProviderId::Claude => {
            let resp = client
                .get("https://api.anthropic.com/api/oauth/usage")
                .bearer_auth(token)
                .header("anthropic-beta", "oauth-2025-04-20")
                .header("user-agent", "claude-cli/2.1.323 (external, cli)")
                .send()
                .await
                .map_err(|_| FetchError::Unavailable("detail.networkError", None))?;
            let sc = resp.status().as_u16();
            let ra = retry_after_secs(&resp);
            let body = resp.json::<Value>().await.unwrap_or(Value::Null);
            (sc, ra, body)
        }
        ProviderId::Codex => {
            let resp = client
                .get("https://chatgpt.com/backend-api/wham/usage")
                .bearer_auth(token)
                .header("user-agent", "CodexBar")
                .send()
                .await
                .map_err(|_| FetchError::Unavailable("detail.networkError", None))?;
            let sc = resp.status().as_u16();
            let ra = retry_after_secs(&resp);
            let body = resp.json::<Value>().await.unwrap_or(Value::Null);
            (sc, ra, body)
        }
        ProviderId::Kimi => {
            let resp = client
                .get("https://api.kimi.com/coding/v1/usages")
                .bearer_auth(token)
                .send()
                .await
                .map_err(|_| FetchError::Unavailable("detail.networkError", None))?;
            let sc = resp.status().as_u16();
            let ra = retry_after_secs(&resp);
            let body = resp.json::<Value>().await.unwrap_or(Value::Null);
            (sc, ra, body)
        }
        ProviderId::Antigravity => {
            // daily- host is REQUIRED: the unprefixed host returns dummy fractions.
            let resp = client
                .post(
                    "https://daily-cloudcode-pa.googleapis.com/v1internal:retrieveUserQuotaSummary",
                )
                .bearer_auth(token)
                .header("user-agent", "antigravity/cli/1.5.28")
                .json(&serde_json::json!({}))
                .send()
                .await
                .map_err(|_| FetchError::Unavailable("detail.networkError", None))?;
            let sc = resp.status().as_u16();
            let ra = retry_after_secs(&resp);
            let body = resp.json::<Value>().await.unwrap_or(Value::Null);
            (sc, ra, body)
        }
    };

    match status_code {
        200..=299 => {}
        401 | 403 => return Err(FetchError::AuthExpired),
        429 => return Err(FetchError::RateLimited(retry_after)),
        other => {
            return Err(FetchError::Unavailable(
                "detail.httpError",
                Some(other as i64),
            ))
        }
    }
    if body.is_null() {
        return Err(FetchError::Unavailable("detail.invalidResponse", None));
    }

    let parsed = match provider {
        ProviderId::Claude => parse_claude_usage(&body, None, now),
        ProviderId::Codex => parse_codex_usage(&body, now),
        ProviderId::Kimi => parse_kimi_usage(&body, now),
        ProviderId::Antigravity => parse_antigravity_quota(&body, None, now),
    };
    parsed.map_err(|_| FetchError::Unavailable("detail.invalidResponse", None))
}

fn retry_after_secs(resp: &reqwest::Response) -> Option<u64> {
    resp.headers()
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
}

async fn compute_snapshots(state: &AppState) -> Vec<ProviderSnapshot> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap_or_default();
    let mut out = Vec::with_capacity(4);

    for provider in ProviderId::all_ordered() {
        let secret = state
            .store
            .get(provider, "default")
            .ok()
            .flatten()
            .filter(|s| !s.trim().is_empty());

        let Some(token) = secret else {
            out.push(empty_snapshot(
                provider,
                SnapshotStatus::AuthRequired,
                login_hint(provider),
            ));
            continue;
        };

        match fetch_live(&client, provider, &token).await {
            Ok(snap) => {
                if let Ok(mut cache) = state.cache.lock() {
                    cache.insert(provider, snap.clone());
                }
                record_samples(state, &snap);
                out.push(snap);
            }
            Err(FetchError::AuthExpired) => {
                out.push(empty_snapshot(
                    provider,
                    SnapshotStatus::AuthExpired,
                    "detail.sessionExpired",
                ));
            }
            Err(FetchError::RateLimited(secs)) => {
                let mut snap = state
                    .cache
                    .lock()
                    .ok()
                    .and_then(|c| c.get(&provider).cloned())
                    .unwrap_or_else(|| {
                        empty_snapshot(
                            provider,
                            SnapshotStatus::Unavailable,
                            "detail.rateLimitedFallback",
                        )
                    });
                snap.status = SnapshotStatus::RateLimited {
                    retry_after_secs: secs,
                };
                snap.stale = true;
                out.push(snap);
            }
            Err(FetchError::Unavailable(key, value)) => {
                let mut snap = state
                    .cache
                    .lock()
                    .ok()
                    .and_then(|c| c.get(&provider).cloned())
                    .unwrap_or_else(|| empty_snapshot(provider, SnapshotStatus::Unavailable, key));
                snap.stale = true;
                snap.detail = Some(key.to_string());
                snap.detail_value = value;
                out.push(snap);
            }
        }
    }
    sort_snapshots(&mut out); // alphabetical: Antigravity, Claude, Codex, Kimi (S1)
    out
}

fn parse_provider(s: &str) -> Result<ProviderId, String> {
    match s.to_ascii_lowercase().as_str() {
        "antigravity" => Ok(ProviderId::Antigravity),
        "claude" => Ok(ProviderId::Claude),
        "codex" => Ok(ProviderId::Codex),
        "kimi" => Ok(ProviderId::Kimi),
        other => Err(format!("unknown provider: {other}")),
    }
}

#[tauri::command]
fn get_settings(state: tauri::State<'_, Arc<AppState>>) -> Result<AppSettings, String> {
    Ok(current_settings(&state))
}

/// Merge-update persisted settings. Language changes rebuild the tray menu
/// immediately so native UI follows the new language without a restart.
#[tauri::command]
fn update_settings(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
    language: Option<String>,
    theme: Option<String>,
    refresh_interval_minutes: Option<u64>,
    alert_threshold_percent: Option<f64>,
) -> Result<AppSettings, String> {
    let mut updated = current_settings(&state);
    let old_language = updated.language.clone();
    if let Some(language) = language {
        if !matches!(language.as_str(), "en" | "es") {
            return Err(format!("unsupported language: {language}"));
        }
        updated.language = language;
    }
    if let Some(theme) = theme {
        updated.theme = theme;
    }
    if let Some(refresh_interval_minutes) = refresh_interval_minutes {
        updated.refresh_interval_minutes = refresh_interval_minutes;
    }
    if let Some(alert_threshold_percent) = alert_threshold_percent {
        updated.alert_threshold_percent = alert_threshold_percent;
    }
    let updated = updated.normalized();

    if let Ok(mut guard) = state.settings.lock() {
        *guard = updated.clone();
    }
    persist_settings(&state, &updated)?;

    if updated.language != old_language {
        if let Some(tray) = app.tray_by_id("omnibar-tray") {
            let menu = tray_menu(&app, &updated.language).map_err(|e| e.to_string())?;
            tray.set_menu(Some(menu)).map_err(|e| e.to_string())?;
            let (_, _, _, _, _, tooltip) = tray_labels(&updated.language);
            tray.set_tooltip(Some(tooltip)).map_err(|e| e.to_string())?;
        }
    }
    Ok(updated)
}

#[tauri::command]
fn get_history(state: tauri::State<'_, Arc<AppState>>) -> Result<Vec<UsageSample>, String> {
    Ok(state.history.lock().map(|h| h.clone()).unwrap_or_default())
}

#[tauri::command]
async fn get_snapshots(
    state: tauri::State<'_, Arc<AppState>>,
) -> Result<Vec<ProviderSnapshot>, String> {
    Ok(compute_snapshots(&state).await)
}

/// Store a pasted API key / token in the OS credential vault. The secret is
/// write-only from the renderer's perspective: it is never read back to the UI.
#[tauri::command]
fn save_secret(
    state: tauri::State<'_, Arc<AppState>>,
    provider: String,
    secret: String,
) -> Result<(), String> {
    let provider = parse_provider(&provider)?;
    let secret = secret.trim();
    if secret.is_empty() {
        return Err("empty secret".into());
    }
    state
        .store
        .set(provider, "default", secret)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_secret(state: tauri::State<'_, Arc<AppState>>, provider: String) -> Result<(), String> {
    let provider = parse_provider(&provider)?;
    state
        .store
        .delete(provider, "default")
        .map_err(|e| e.to_string())
}

fn show_window(app: &tauri::AppHandle, label: &str) {
    use tauri::Manager;
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Open the standalone Settings window (same navigation as reference apps).
#[tauri::command]
fn open_settings(app: tauri::AppHandle) {
    show_window(&app, "settings");
}

/// Open the extended panel window (used by clicking the widget bar).
#[tauri::command]
fn open_panel(app: tauri::AppHandle) {
    show_window(&app, "panel");
}

fn toggle_window(app: &tauri::AppHandle, label: &str) {
    use tauri::Manager;
    if let Some(window) = app.get_webview_window(label) {
        if window.is_visible().unwrap_or(false) {
            let _ = window.hide();
        } else {
            let _ = window.show();
            let _ = window.set_focus();
        }
    }
}

fn main() {
    let state = Arc::new(AppState {
        store: KeyringStore,
        cache: Mutex::new(HashMap::new()),
        settings: Mutex::new(AppSettings::default()),
        settings_path: Mutex::new(None),
        history: Mutex::new(Vec::new()),
        history_path: Mutex::new(None),
    });

    tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .manage(state.clone())
        .setup(move |app| {
            use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
            use tauri::Emitter;
            use tauri::Manager as _;

            // Load persisted settings (language/theme/interval/threshold).
            if let Ok(dir) = app.path().app_config_dir() {
                let path = dir.join("settings.json");
                if let Ok(mut slot) = state.settings_path.lock() {
                    *slot = Some(path.clone());
                }
                if let Ok(mut slot) = state.settings.lock() {
                    *slot = AppSettings::load(&path);
                }
                // Load sampled usage history (trend/daily charts).
                let history_path = dir.join("history.jsonl");
                if let Ok(mut slot) = state.history_path.lock() {
                    *slot = Some(history_path.clone());
                }
                if let Ok(mut slot) = state.history.lock() {
                    let content = std::fs::read_to_string(&history_path).unwrap_or_default();
                    *slot = parse_history_lines(&content);
                    prune_old(&mut slot, now_unix(), 30 * 86_400);
                }
            }
            let lang = current_settings(&state).language;
            let menu = tray_menu(app.handle(), &lang)?;
            let (_, _, _, _, _, tooltip) = tray_labels(&lang);

            let tray = TrayIconBuilder::with_id("omnibar-tray")
                .icon(
                    app.default_window_icon()
                        .cloned()
                        .expect("bundled app icon required (icons/icon.png)"),
                )
                .tooltip(tooltip)
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "refresh" => {
                        use tauri::Manager as _;
                        let st = app.state::<Arc<AppState>>().inner().clone();
                        let handle = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let snaps = compute_snapshots(&st).await;
                            let _ = handle.emit("snapshots-updated", &snaps);
                        });
                        toggle_window(app, "panel");
                    }
                    "settings" => show_window(app, "settings"),
                    "widget" => toggle_window(app, "widget"),
                    "autostart" => {
                        use tauri_plugin_autostart::ManagerExt as _;
                        let m = app.autolaunch();
                        if m.is_enabled().unwrap_or(false) {
                            let _ = m.disable();
                        } else {
                            let _ = m.enable();
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_window(tray.app_handle(), "panel");
                    }
                })
                .build(app)?;
            // The tray icon must outlive setup(): dropping the handle unregisters it.
            std::mem::forget(tray);

            // Periodic refresh: push sanitized snapshots to any open window.
            let handle = app.handle().clone();
            let periodic_state = state.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    // Interval is re-read each cycle so settings apply live.
                    let mins = current_settings(&periodic_state)
                        .refresh_interval_minutes
                        .max(1);
                    tokio::time::sleep(Duration::from_secs(mins * 60)).await;
                    let snaps = compute_snapshots(&periodic_state).await;
                    let _ = handle.emit("snapshots-updated", &snaps);
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshots,
            save_secret,
            delete_secret,
            get_settings,
            update_settings,
            open_settings,
            open_panel,
            get_history
        ])
        .run(tauri::generate_context!())
        .expect("error while running OmniBar");
}
