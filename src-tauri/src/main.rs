//! OmniBar Windows tray app backend.
//!
//! Security model: the Rust backend owns ALL secrets (OS Credential Manager
//! via the `keyring` crate) and ALL network requests. The React renderer only
//! receives sanitized [`ProviderSnapshot`]s — secrets are never sent to the
//! frontend, logged, or included in error messages.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use omnibar_core::providers::{
    parse_antigravity_quota, parse_claude_usage, parse_codex_usage, parse_kimi_usage,
};
use omnibar_core::{
    sort_snapshots, ProviderId, ProviderSnapshot, SecretStore, SnapshotStatus, VaultError,
};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const VAULT_SERVICE: &str = "OmniBar";
const REFRESH_INTERVAL_SECS: u64 = 300; // 5 minutes, adaptive refresh is a later task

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
    }
}

fn login_hint(provider: ProviderId) -> &'static str {
    match provider {
        ProviderId::Claude => {
            "Paste a Claude OAuth token in Settings — OmniBar does not need the Claude Code CLI installed."
        }
        ProviderId::Codex => {
            "Paste a Codex/ChatGPT OAuth token (or PAT) in Settings — no Codex CLI required."
        }
        ProviderId::Kimi => {
            "Paste a Kimi Code API key (sk-kimi-…) in Settings, or use Kimi device login."
        }
        ProviderId::Antigravity => {
            "Import an Antigravity/Google access token in Settings (Antigravity has no public OAuth client to log in with directly)."
        }
    }
}

#[derive(Debug)]
enum FetchError {
    AuthExpired,
    RateLimited(Option<u64>),
    /// Sanitized message only — never contains the token or response body.
    Unavailable(String),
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
                .map_err(|e| {
                    FetchError::Unavailable(format!("network error ({})", e.is_timeout()))
                })?;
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
                .map_err(|_| FetchError::Unavailable("network error".into()))?;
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
                .map_err(|_| FetchError::Unavailable("network error".into()))?;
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
                .map_err(|_| FetchError::Unavailable("network error".into()))?;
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
            return Err(FetchError::Unavailable(format!(
                "provider returned HTTP {other}"
            )))
        }
    }
    if body.is_null() {
        return Err(FetchError::Unavailable("invalid response body".into()));
    }

    let parsed = match provider {
        ProviderId::Claude => parse_claude_usage(&body, None, now),
        ProviderId::Codex => parse_codex_usage(&body, now),
        ProviderId::Kimi => parse_kimi_usage(&body, now),
        ProviderId::Antigravity => parse_antigravity_quota(&body, None, now),
    };
    parsed.map_err(|e| FetchError::Unavailable(e.to_string()))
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
                out.push(snap);
            }
            Err(FetchError::AuthExpired) => {
                out.push(empty_snapshot(
                    provider,
                    SnapshotStatus::AuthExpired,
                    "Session expired — paste a fresh token in Settings.",
                ));
            }
            Err(FetchError::RateLimited(secs)) => {
                let mut snap = state
                    .cache
                    .lock()
                    .ok()
                    .and_then(|c| c.get(&provider).cloned())
                    .unwrap_or_else(|| {
                        empty_snapshot(provider, SnapshotStatus::Unavailable, "rate limited")
                    });
                snap.status = SnapshotStatus::RateLimited {
                    retry_after_secs: secs,
                };
                snap.stale = true;
                out.push(snap);
            }
            Err(FetchError::Unavailable(msg)) => {
                let mut snap = state
                    .cache
                    .lock()
                    .ok()
                    .and_then(|c| c.get(&provider).cloned())
                    .unwrap_or_else(|| empty_snapshot(provider, SnapshotStatus::Unavailable, &msg));
                snap.stale = true;
                snap.detail = Some(msg);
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
    });

    tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .manage(state.clone())
        .setup(move |app| {
            use tauri::menu::{Menu, MenuItem};
            use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
            use tauri::Emitter;

            let refresh_item =
                MenuItem::with_id(app, "refresh", "Refresh quotas", true, None::<&str>)?;
            let widget_item =
                MenuItem::with_id(app, "widget", "Toggle floating widget", true, None::<&str>)?;
            let autostart_item =
                MenuItem::with_id(app, "autostart", "Start with Windows", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit OmniBar", true, None::<&str>)?;
            let menu = Menu::with_items(
                app,
                &[&refresh_item, &widget_item, &autostart_item, &quit_item],
            )?;

            let tray = TrayIconBuilder::with_id("omnibar-tray")
                .icon(
                    app.default_window_icon()
                        .cloned()
                        .expect("bundled app icon required (icons/icon.png)"),
                )
                .tooltip("OmniBar — AI plan quotas")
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
                    tokio::time::sleep(Duration::from_secs(REFRESH_INTERVAL_SECS)).await;
                    let snaps = compute_snapshots(&periodic_state).await;
                    let _ = handle.emit("snapshots-updated", &snaps);
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshots,
            save_secret,
            delete_secret
        ])
        .run(tauri::generate_context!())
        .expect("error while running OmniBar");
}
