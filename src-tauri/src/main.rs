//! OmniBar Windows tray app backend.
//!
//! Security model: the Rust backend owns ALL secrets (OS Credential Manager
//! via the `keyring` crate) and ALL network requests. The React renderer only
//! receives sanitized [`ProviderSnapshot`]s — secrets are never sent to the
//! frontend, logged, or included in error messages.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use omnibar_core::auth::{
    antigravity_authorize_url, claude_authorize_url, claude_code_payload, claude_refresh_payload,
    codex_authorize_url, codex_code_payload, codex_refresh_payload,
    kimi_device_authorization_payload, kimi_device_token_payload, kimi_refresh_payload,
    parse_stored_secret, parse_token_response, pkce_challenge, TokenSet, ANTIGRAVITY_CLIENT_ID,
    ANTIGRAVITY_CLIENT_SECRET,
};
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
    /// Theme ids from src/themes/registry.ts (the Gentle Shell themes)
    pub theme: String,
    /// UI font option id (src/fonts/registry.ts UI_FONT_OPTIONS)
    #[serde(default)]
    pub font: String,
    /// Mono font option id (src/fonts/registry.ts MONO_FONT_OPTIONS)
    #[serde(default)]
    pub mono_font: String,
    pub refresh_interval_minutes: u64,
    pub alert_threshold_percent: f64,
    /// Show the widget bar at startup (independent surface toggle).
    #[serde(default)]
    pub widget_on_startup: bool,
    /// Show the panel at startup (independent surface toggle).
    #[serde(default)]
    pub panel_on_startup: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: "en".into(),
            theme: "gentle".into(),
            font: "system".into(),
            mono_font: "consolas".into(),
            refresh_interval_minutes: 5,
            alert_threshold_percent: 20.0,
            widget_on_startup: false,
            panel_on_startup: false,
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
            "clay"
                | "clay-light"
                | "gentle"
                | "gentleman-cute"
                | "gentleman-sexy"
                | "studio"
                | "studio-light"
                // Animated example themes from Gentle Shell (see themes/registry.ts)
                | "aurora"
                | "cloud-drift"
                | "context-rain"
                | "egdev-pulso"
                | "fireflies"
                | "heavy-rain-forest"
                | "honu-lagoon"
                | "jellyfish"
                | "koi-pond"
                | "lantern-night"
                | "moonlit"
                | "neon-rain"
                | "panda"
                | "petals"
                | "rosefall"
                | "rosefall-pink"
                | "sakura-dusk"
                | "snow-cabin"
                | "star-voyage"
                | "tube-amp"
                | "oled-black"
                | "dracula"
                | "nord"
                | "tokyo-night"
                | "catppuccin-mocha"
                | "catppuccin-macchiato"
                | "gruvbox-dark"
                | "one-dark"
                | "solarized-dark"
                | "rose-pine"
                | "kanagawa"
                | "everforest"
                | "monokai"
                | "ayu-dark"
                | "night-owl"
                | "github-dark"
                | "material"
                | "synthwave-84"
                | "github-light"
                | "catppuccin-latte"
        ) {
            self.theme = "gentle".into();
        }
        // Font settings store either a curated option id or an installed
        // family name from list_fonts(); accept any non-empty short name.
        self.font = self.font.trim().to_string();
        if self.font.is_empty() || self.font.chars().count() > 80 {
            self.font = "system".into();
        }
        self.mono_font = self.mono_font.trim().to_string();
        if self.mono_font.is_empty() || self.mono_font.chars().count() > 80 {
            self.mono_font = "consolas".into();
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
            "Ajustes",
            "Mostrar u ocultar la barra",
            "Iniciar con Windows",
            "Salir de OmniBar",
            "OmniBar — cuotas de planes de IA",
        ),
        _ => (
            "Refresh quotas",
            "Settings",
            "Show/hide floating bar",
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
    /// In-flight browser login flows, keyed by provider.
    pending_auth: Mutex<HashMap<ProviderId, PendingAuth>>,
}

#[derive(Debug, Clone)]
struct PendingAuth {
    verifier: Option<String>,
    state: Option<String>,
    device_code: Option<String>,
    /// pending | complete | failed:<reason>
    status: String,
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
    let mut snap = parsed.map_err(|_| FetchError::Unavailable("detail.invalidResponse", None))?;
    if provider == ProviderId::Antigravity {
        // Best-effort plan label from loadCodeAssist (quota already parsed).
        if let Ok(plan) = fetch_antigravity_plan(client, token).await {
            if !plan.is_empty() {
                snap.plan = Some(plan);
            }
        }
    }
    Ok(snap)
}

/// Google AI plan/tier label via loadCodeAssist (best-effort, never fatal).
async fn fetch_antigravity_plan(client: &reqwest::Client, token: &str) -> Result<String, String> {
    let resp = client
        .post("https://daily-cloudcode-pa.googleapis.com/v1internal:loadCodeAssist")
        .bearer_auth(token)
        .header("user-agent", "antigravity/cli/1.5.28")
        .json(&serde_json::json!({ "metadata": { "ideType": "ANTIGRAVITY" } }))
        .send()
        .await
        .map_err(|_| "network error".to_string())?;
    if !resp.status().is_success() {
        return Err(format!("loadCodeAssist HTTP {}", resp.status().as_u16()));
    }
    let body = resp.json::<Value>().await.map_err(|e| e.to_string())?;
    for key in ["currentTier", "paidTier"] {
        if let Some(tier) = body.get(key) {
            if let Some(name) = tier
                .get("name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                return Ok(name.to_string());
            }
            if let Some(id) = tier
                .get("id")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                return Ok(id.to_string());
            }
        }
    }
    Ok(String::new())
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

fn random_from(alphabet: &str, len: usize) -> String {
    let alpha: Vec<char> = alphabet.chars().collect();
    let mut seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E3779B97F4A7C15)
        ^ ((std::process::id() as u64) << 32)
        ^ 0xA0761D6478BD642F;
    (0..len)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            alpha[(seed % alpha.len() as u64) as usize]
        })
        .collect()
}

fn open_url(url: &str) {
    #[cfg(target_os = "windows")]
    // NOTE: never `cmd /C start` here — cmd treats '&' in the URL as a command
    // separator and truncates the query string (Google: missing response_type).
    let _ = std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

fn form_pairs(v: &Value) -> Vec<(String, String)> {
    match v.as_object() {
        Some(obj) => obj
            .iter()
            .map(|(k, val)| {
                let text = val
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| val.to_string());
                (k.clone(), text)
            })
            .collect(),
        None => Vec::new(),
    }
}

fn auth_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent("OmniBar/0.1.0")
        .build()
        .unwrap_or_default()
}

async fn post_form(
    client: &reqwest::Client,
    url: &str,
    pairs: &[(String, String)],
    headers: &[(&str, &str)],
) -> Result<(u16, Value), String> {
    let mut req = client
        .post(url)
        .header("Accept", "application/json")
        .form(pairs);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let resp = req.send().await.map_err(|_| "network error".to_string())?;
    let status = resp.status().as_u16();
    let body = resp.json::<Value>().await.unwrap_or(Value::Null);
    Ok((status, body))
}

async fn post_json(
    client: &reqwest::Client,
    url: &str,
    body: &Value,
    headers: &[(&str, &str)],
) -> Result<(u16, Value), String> {
    let mut req = client
        .post(url)
        .header("Accept", "application/json")
        .json(body);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let resp = req.send().await.map_err(|_| "network error".to_string())?;
    let status = resp.status().as_u16();
    let value = resp.json::<Value>().await.unwrap_or(Value::Null);
    Ok((status, value))
}

fn store_tokens(state: &AppState, provider: ProviderId, tokens: &TokenSet) -> Result<(), String> {
    let secret = serde_json::to_string(tokens).map_err(|e| e.to_string())?;
    state
        .store
        .set(provider, "default", &secret)
        .map_err(|e| e.to_string())
}

/// Antigravity OAuth client with env overrides (ANTIGRAVITY_OAUTH_CLIENT_ID/SECRET).
fn antigravity_client_credentials() -> (String, String) {
    let id = std::env::var("ANTIGRAVITY_OAUTH_CLIENT_ID")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| ANTIGRAVITY_CLIENT_ID.to_string());
    let secret = std::env::var("ANTIGRAVITY_OAUTH_CLIENT_SECRET")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| ANTIGRAVITY_CLIENT_SECRET.to_string());
    (id, secret)
}

fn antigravity_refresh_payload_env(refresh_token: &str) -> Value {
    let (id, secret) = antigravity_client_credentials();
    serde_json::json!({
        "grant_type": "refresh_token",
        "refresh_token": refresh_token,
        "client_id": id,
        "client_secret": secret,
    })
}

fn antigravity_code_payload_env(code: &str, verifier: &str) -> Value {
    let (id, secret) = antigravity_client_credentials();
    serde_json::json!({
        "grant_type": "authorization_code",
        "code": code,
        "client_id": id,
        "client_secret": secret,
        "redirect_uri": omnibar_core::auth::ANTIGRAVITY_REDIRECT_URI,
        "code_verifier": verifier,
    })
}

/// Exchange a refresh token for a fresh TokenSet (Claude/Kimi/Codex endpoints).
/// Providers that do not return a new refresh token keep the previous one.
async fn refresh_provider(provider: ProviderId, refresh_token: &str) -> Result<TokenSet, String> {
    let client = auth_http_client();
    let (status, body) = match provider {
        ProviderId::Claude => {
            post_json(
                &client,
                "https://platform.claude.com/v1/oauth/token",
                &claude_refresh_payload(refresh_token),
                &[("anthropic-beta", "oauth-2025-04-20")],
            )
            .await?
        }
        ProviderId::Kimi => {
            post_form(
                &client,
                "https://auth.kimi.com/api/oauth/token",
                &form_pairs(&kimi_refresh_payload(refresh_token)),
                &[],
            )
            .await?
        }
        ProviderId::Codex => {
            post_form(
                &client,
                "https://auth.openai.com/oauth/token",
                &form_pairs(&codex_refresh_payload(refresh_token)),
                &[],
            )
            .await?
        }
        ProviderId::Antigravity => {
            post_form(
                &client,
                "https://oauth2.googleapis.com/token",
                &form_pairs(&antigravity_refresh_payload_env(refresh_token)),
                &[],
            )
            .await?
        }
    };
    if !(200..300).contains(&status) {
        return Err(format!("token refresh HTTP {status}"));
    }
    let mut tokens = parse_token_response(&body)?;
    if tokens.refresh_token.is_none() {
        tokens.refresh_token = Some(refresh_token.to_string());
    }
    Ok(tokens)
}

fn snapshot_from_error(
    state: &AppState,
    provider: ProviderId,
    err: FetchError,
) -> ProviderSnapshot {
    match err {
        FetchError::AuthExpired => empty_snapshot(
            provider,
            SnapshotStatus::AuthExpired,
            "detail.sessionExpired",
        ),
        FetchError::RateLimited(secs) => {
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
            snap
        }
        FetchError::Unavailable(key, value) => {
            let mut snap = state
                .cache
                .lock()
                .ok()
                .and_then(|c| c.get(&provider).cloned())
                .unwrap_or_else(|| empty_snapshot(provider, SnapshotStatus::Unavailable, key));
            snap.stale = true;
            snap.detail = Some(key.to_string());
            snap.detail_value = value;
            snap
        }
    }
}

fn accept_snapshot(state: &AppState, snap: ProviderSnapshot) -> ProviderSnapshot {
    if let Ok(mut cache) = state.cache.lock() {
        cache.insert(snap.provider, snap.clone());
    }
    record_samples(state, &snap);
    snap
}

/// One provider's snapshot: live fetch, one refresh-token retry on 401/403,
/// then last-known-good stale data on transient failures.
async fn resolve_snapshot(
    state: &AppState,
    client: &reqwest::Client,
    provider: ProviderId,
    stored: &omnibar_core::auth::StoredCredential,
) -> ProviderSnapshot {
    match fetch_live(client, provider, &stored.access_token).await {
        Ok(snap) => accept_snapshot(state, snap),
        Err(FetchError::AuthExpired) => {
            if let Some(refresh) = stored.refresh_token.clone() {
                if let Ok(tokens) = refresh_provider(provider, &refresh).await {
                    let _ = store_tokens(state, provider, &tokens);
                    return match fetch_live(client, provider, &tokens.access_token).await {
                        Ok(snap) => accept_snapshot(state, snap),
                        Err(e) => snapshot_from_error(state, provider, e),
                    };
                }
            }
            snapshot_from_error(state, provider, FetchError::AuthExpired)
        }
        Err(e) => snapshot_from_error(state, provider, e),
    }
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

        let Some(secret) = secret else {
            out.push(empty_snapshot(
                provider,
                SnapshotStatus::AuthRequired,
                login_hint(provider),
            ));
            continue;
        };

        let stored = parse_stored_secret(&secret);
        let snap = resolve_snapshot(state, &client, provider, &stored).await;
        out.push(snap);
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
    font: Option<String>,
    mono_font: Option<String>,
    refresh_interval_minutes: Option<u64>,
    alert_threshold_percent: Option<f64>,
    widget_on_startup: Option<bool>,
    panel_on_startup: Option<bool>,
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
    if let Some(font) = font {
        updated.font = font;
    }
    if let Some(mono_font) = mono_font {
        updated.mono_font = mono_font;
    }
    if let Some(refresh_interval_minutes) = refresh_interval_minutes {
        updated.refresh_interval_minutes = refresh_interval_minutes;
    }
    if let Some(alert_threshold_percent) = alert_threshold_percent {
        updated.alert_threshold_percent = alert_threshold_percent;
    }
    if let Some(widget_on_startup) = widget_on_startup {
        updated.widget_on_startup = widget_on_startup;
    }
    if let Some(panel_on_startup) = panel_on_startup {
        updated.panel_on_startup = panel_on_startup;
    }
    let updated = updated.normalized();

    if let Ok(mut guard) = state.settings.lock() {
        *guard = updated.clone();
    }
    persist_settings(&state, &updated)?;
    {
        use tauri::Emitter as _;
        let _ = app.emit("settings-updated", &updated);
    }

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

/// Set the window's VISIBLE top-left at (visible_x, visible_y), compensating
/// for the invisible shadow frame Windows includes in outer positions.
fn set_visible_position(window: &tauri::WebviewWindow, visible_x: i32, visible_y: i32) {
    let outer_pos = window
        .outer_position()
        .unwrap_or(tauri::PhysicalPosition { x: 0, y: 0 });
    let inner_pos = window.inner_position().unwrap_or(outer_pos);
    // outer_pos is up-left of inner_pos by the shadow inset (shx/shy <= 0),
    // so the outer position must be shifted by that same (negative) offset.
    let shx = outer_pos.x - inner_pos.x;
    let shy = outer_pos.y - inner_pos.y;
    let _ = window.set_position(tauri::PhysicalPosition {
        x: visible_x + shx,
        y: visible_y + shy,
    });
}

/// Visible (inner) size in physical pixels, falling back to outer size.
fn visible_size(window: &tauri::WebviewWindow) -> (i32, i32) {
    if let Ok(s) = window.inner_size() {
        if s.width > 0 && s.height > 0 {
            return (s.width as i32, s.height as i32);
        }
    }
    let o = window.outer_size().unwrap_or(tauri::PhysicalSize {
        width: 0,
        height: 0,
    });
    (o.width as i32, o.height as i32)
}

/// Spawn position flush against the corner where the taskbar ends (where the
/// tray lives), for any taskbar edge: bottom→bottom-right, top→top-right,
/// left→bottom-left, right→bottom-right. The occupied edge is detected by
/// comparing the monitor's work area against its full area (largest inset).
#[derive(Debug, Clone, Copy, PartialEq)]
enum TaskbarSide {
    Bottom,
    Top,
    Left,
    Right,
}

fn taskbar_side(monitor: &tauri::Monitor) -> TaskbarSide {
    let wa = monitor.work_area();
    let mp = monitor.position();
    let ms = monitor.size();
    let left = wa.position.x - mp.x;
    let top = wa.position.y - mp.y;
    let right = (mp.x + ms.width as i32) - (wa.position.x + wa.size.width as i32);
    let bottom = (mp.y + ms.height as i32) - (wa.position.y + wa.size.height as i32);
    if left > 0 && left >= top && left >= right && left >= bottom {
        TaskbarSide::Left
    } else if top > 0 && top >= right && top >= bottom {
        TaskbarSide::Top
    } else if right > bottom {
        TaskbarSide::Right
    } else {
        TaskbarSide::Bottom
    }
}

fn taskbar_corner_spawn(monitor: &tauri::Monitor, w: i32, h: i32) -> (i32, i32) {
    let wa = monitor.work_area();
    let x0 = wa.position.x;
    let y0 = wa.position.y;
    let x1 = x0 + wa.size.width as i32;
    let y1 = y0 + wa.size.height as i32;
    // Flush (0px) against the taskbar edge, at the end where the tray lives.
    match taskbar_side(monitor) {
        TaskbarSide::Left => (x0, y1 - h),
        TaskbarSide::Top => (x1 - w, y0),
        TaskbarSide::Right | TaskbarSide::Bottom => (x1 - w, y1 - h),
    }
}

/// Show the panel positioned next to the tray icon (or bottom-right of the
/// work area when there is no tray rect, e.g. single-instance callback).
fn show_panel_positioned(
    app: &tauri::AppHandle,
    anchor: Option<(tauri::PhysicalPosition<f64>, tauri::PhysicalSize<u32>)>,
) {
    use tauri::Manager;
    let Some(window) = app.get_webview_window("panel") else {
        return;
    };
    let _ = window.show();
    let _ = window.set_focus();
    let Ok(outer) = window.outer_size() else {
        return;
    };
    // Monitor containing the tray icon rect (never the click point's guess):
    // spawn is anchored to the icon's own rectangle, then clamped on-screen.
    let monitor = anchor
        .as_ref()
        .and_then(|(pos, size)| {
            window
                .monitor_from_point(
                    pos.x + size.width as f64 / 2.0,
                    pos.y + size.height as f64 / 2.0,
                )
                .ok()
                .flatten()
        })
        .or_else(|| window.primary_monitor().ok().flatten())
        .or_else(|| window.current_monitor().ok().flatten());
    let (area_pos, area_size) = monitor
        .as_ref()
        .map(|m| {
            let wa = m.work_area();
            (wa.position, wa.size)
        })
        .unwrap_or_else(|| {
            (
                tauri::PhysicalPosition { x: 0, y: 0 },
                tauri::PhysicalSize {
                    width: 1920,
                    height: 1040,
                },
            )
        });
    let (pw, ph) = visible_size(&window);
    let _ = outer;
    // Spawn is ALWAYS the taskbar corner of the tray icon's monitor —
    // never derived from the click point or the overflow flyout rect,
    // which left the panel inset from the screen edge.
    let (mut x, mut y) = if let Some(m) = monitor.as_ref() {
        taskbar_corner_spawn(m, pw, ph)
    } else {
        (
            area_pos.x + area_size.width as i32 - pw - 4,
            area_pos.y + area_size.height as i32 - ph - 4,
        )
    };
    x = x.clamp(
        area_pos.x,
        (area_pos.x + area_size.width as i32 - pw).max(area_pos.x),
    );
    y = y.clamp(
        area_pos.y,
        (area_pos.y + area_size.height as i32 - ph).max(area_pos.y),
    );
    set_visible_position(&window, x, y);
    let _ = window.set_focus();
}

/// Spawn the widget bar in the corner above the taskbar (bottom-right of the
/// work area), like a tray accessory. Manual drags afterwards are respected
/// until it is hidden and shown again.
/// Installed font families on this machine (Windows registry / fc-list),
/// deduped by family (style variants like Bold/Italic collapse to the base
/// family) and sorted — like Gentle Shell's system font picker.
#[tauri::command]
fn list_fonts() -> Vec<String> {
    #[cfg(windows)]
    {
        windows_list_fonts()
    }
    #[cfg(not(windows))]
    {
        unix_list_fonts()
    }
}

#[cfg(windows)]
fn font_family_from_value_name(raw: &str) -> Option<String> {
    let mut name = raw.trim().to_string();
    for suffix in [" (TrueType)", " (OpenType)"] {
        if let Some(stripped) = name.strip_suffix(suffix) {
            name = stripped.to_string();
        }
    }
    loop {
        let mut changed = false;
        for style in [
            " Negrita Cursiva",
            " Negrita",
            " Cursiva",
            " Bold Italic",
            " Bold",
            " Italic",
            " Oblique",
            " Semibold",
            " Extralight",
            " Ultralight",
            " Light",
            " Medium",
            " Regular",
            " Thin",
            " Heavy",
            " Condensed",
            " Narrow",
            " Roman",
            " Book",
        ] {
            if let Some(stripped) = name.strip_suffix(style) {
                if !stripped.is_empty() {
                    name = stripped.to_string();
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

#[cfg(windows)]
fn windows_list_fonts() -> Vec<String> {
    let mut families = std::collections::BTreeSet::new();
    for hive in [
        r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts",
        r"HKCU\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts",
    ] {
        if let Ok(out) = std::process::Command::new("reg.exe")
            .args(["query", hive])
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                let Some(idx) = line.find("REG_SZ") else {
                    continue;
                };
                if let Some(family) = font_family_from_value_name(line[..idx].trim()) {
                    families.insert(family);
                }
            }
        }
    }
    families.into_iter().collect()
}

#[cfg(not(windows))]
fn unix_list_fonts() -> Vec<String> {
    let mut families = std::collections::BTreeSet::new();
    if let Ok(out) = std::process::Command::new("fc-list")
        .args([":", "family"])
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            if let Some(family) = line.split(',').next() {
                let family = family.trim();
                if !family.is_empty() {
                    families.insert(family.to_string());
                }
            }
        }
    }
    families.into_iter().collect()
}

fn toggle_widget_window(app: &tauri::AppHandle) {
    use tauri::Manager;
    let Some(window) = app.get_webview_window("widget") else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
        return;
    }
    let _ = window.show();
    let (vw, vh) = visible_size(&window);
    let (x, y) = window
        .primary_monitor()
        .ok()
        .flatten()
        .map(|m| taskbar_corner_spawn(&m, vw, vh))
        .unwrap_or((1920 - vw, 1040 - vh));
    set_visible_position(&window, x, y);
}

/// Toggle the widget bar (titlebar widget button).
#[tauri::command]
fn toggle_widget(app: tauri::AppHandle) {
    toggle_widget_window(&app);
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

fn set_pending_status(state: &AppState, provider: ProviderId, status: &str) {
    if let Ok(mut map) = state.pending_auth.lock() {
        match map.get_mut(&provider) {
            Some(p) => p.status = status.to_string(),
            None => {
                map.insert(
                    provider,
                    PendingAuth {
                        verifier: None,
                        state: None,
                        device_code: None,
                        status: status.to_string(),
                    },
                );
            }
        }
    }
}

const PKCE_ALPHABET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

#[tauri::command]
fn start_claude_login(state: tauri::State<'_, Arc<AppState>>) -> Result<String, String> {
    let verifier = random_from(PKCE_ALPHABET, 64);
    let state_token = random_from(PKCE_ALPHABET, 32);
    let url = claude_authorize_url(&state_token, &pkce_challenge(&verifier));
    if let Ok(mut map) = state.pending_auth.lock() {
        map.insert(
            ProviderId::Claude,
            PendingAuth {
                verifier: Some(verifier),
                state: Some(state_token),
                device_code: None,
                status: "pending".into(),
            },
        );
    }
    open_url(&url);
    Ok(url)
}

#[tauri::command]
async fn complete_claude_login(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
    code: String,
) -> Result<(), String> {
    let pending = {
        let map = state.pending_auth.lock().map_err(|e| e.to_string())?;
        map.get(&ProviderId::Claude)
            .cloned()
            .ok_or_else(|| "no pending Claude login".to_string())?
    };
    let verifier = pending.verifier.ok_or("no pending Claude login")?;
    let input = code.trim().to_string();
    let (code_value, state_value) = if input.starts_with("http") {
        let url = reqwest::Url::parse(&input).map_err(|e| e.to_string())?;
        let mut c = None;
        let mut s = None;
        for (k, v) in url.query_pairs() {
            if k == "code" {
                c = Some(v.into_owned());
            } else if k == "state" {
                s = Some(v.into_owned());
            }
        }
        (c.ok_or("no code in pasted URL")?, s)
    } else if let Some((c, s)) = input.split_once('#') {
        (c.to_string(), Some(s.to_string()))
    } else {
        (input, None)
    };
    if let (Some(expected), Some(got)) = (pending.state.as_deref(), state_value.as_deref()) {
        if expected != got {
            return Err("state mismatch".into());
        }
    }
    let client = auth_http_client();
    let (status, body) = post_json(
        &client,
        "https://platform.claude.com/v1/oauth/token",
        &claude_code_payload(&code_value, &verifier),
        &[("anthropic-beta", "oauth-2025-04-20")],
    )
    .await?;
    if !(200..300).contains(&status) {
        set_pending_status(&state, ProviderId::Claude, "failed:api");
        return Err(format!("Claude token exchange HTTP {status}"));
    }
    let tokens = parse_token_response(&body)?;
    store_tokens(&state, ProviderId::Claude, &tokens)?;
    if let Ok(mut map) = state.pending_auth.lock() {
        map.remove(&ProviderId::Claude);
    }
    {
        use tauri::Emitter as _;
        let snaps = compute_snapshots(&state).await;
        let _ = app.emit("snapshots-updated", &snaps);
    }
    Ok(())
}

/// Shared loopback OAuth callback: binds 127.0.0.1:<port>, waits up to 5 min
/// for the provider redirect, then exchanges the code for tokens.
async fn begin_loopback_login(
    app: &tauri::AppHandle,
    state: &Arc<AppState>,
    provider: ProviderId,
    port: u16,
    verifier: String,
    expected_state: String,
    url: String,
) -> Result<String, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(|e| format!("cannot bind loopback port {port}: {e}"))?;
    open_url(&url);
    let st = state.clone();
    let app_c = app.clone();
    tauri::async_runtime::spawn(async move {
        use tauri::Emitter as _;
        let accepted = tokio::time::timeout(Duration::from_secs(300), listener.accept()).await;
        let run = async {
            let (mut stream, _) = accepted
                .map_err(|_| "timeout".to_string())?
                .map_err(|e| e.to_string())?;
            let mut buf = vec![0u8; 8192];
            let n = stream.read(&mut buf).await.map_err(|e| e.to_string())?;
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            let body = "OmniBar login received. You can close this tab.";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes()).await;
            let _ = stream.flush().await;
            let target = request.split_whitespace().nth(1).unwrap_or("");
            let query = target.split('?').nth(1).unwrap_or("");
            let mut code: Option<String> = None;
            let mut state_got: Option<String> = None;
            for pair in query.split('&') {
                if let Some((k, v)) = pair.split_once('=') {
                    if k == "code" {
                        code = Some(v.to_string());
                    } else if k == "state" {
                        state_got = Some(v.to_string());
                    }
                }
            }
            let code = code.ok_or_else(|| "no code in callback".to_string())?;
            if let Some(got) = state_got.as_deref() {
                if got != expected_state {
                    return Err("state mismatch".to_string());
                }
            }
            let client = auth_http_client();
            let (status, body) = match provider {
                ProviderId::Antigravity => {
                    post_form(
                        &client,
                        "https://oauth2.googleapis.com/token",
                        &form_pairs(&antigravity_code_payload_env(&code, &verifier)),
                        &[],
                    )
                    .await?
                }
                _ => {
                    post_form(
                        &client,
                        "https://auth.openai.com/oauth/token",
                        &form_pairs(&codex_code_payload(&code, &verifier)),
                        &[],
                    )
                    .await?
                }
            };
            if !(200..300).contains(&status) {
                return Err(format!("token exchange HTTP {status}"));
            }
            let tokens = parse_token_response(&body)?;
            store_tokens(&st, provider, &tokens)?;
            Ok::<(), String>(())
        };
        match run.await {
            Ok(()) => {
                set_pending_status(&st, provider, "complete");
                let snaps = compute_snapshots(&st).await;
                let _ = app_c.emit("snapshots-updated", &snaps);
            }
            Err(reason) => set_pending_status(
                &st,
                provider,
                &format!("failed:{}", reason.chars().take(80).collect::<String>()),
            ),
        }
    });
    Ok(url)
}

#[tauri::command]
async fn start_codex_login(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
) -> Result<String, String> {
    let verifier = random_from(PKCE_ALPHABET, 64);
    let state_token = random_from(PKCE_ALPHABET, 32);
    if let Ok(mut map) = state.pending_auth.lock() {
        map.insert(
            ProviderId::Codex,
            PendingAuth {
                verifier: Some(verifier.clone()),
                state: Some(state_token.clone()),
                device_code: None,
                status: "pending".into(),
            },
        );
    }
    let url = codex_authorize_url(&state_token, &pkce_challenge(&verifier));
    begin_loopback_login(
        &app,
        &state,
        ProviderId::Codex,
        1455,
        verifier,
        state_token,
        url,
    )
    .await
}

/// Antigravity login: Google loopback flow on the official client's port.
/// Uses the public installed-app OAuth client (env-overridable, see
/// antigravity_client_credentials). No agy/Antigravity install required.
#[tauri::command]
async fn start_antigravity_login(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
) -> Result<String, String> {
    let verifier = random_from(PKCE_ALPHABET, 64);
    let state_token = random_from(PKCE_ALPHABET, 32);
    if let Ok(mut map) = state.pending_auth.lock() {
        map.insert(
            ProviderId::Antigravity,
            PendingAuth {
                verifier: Some(verifier.clone()),
                state: Some(state_token.clone()),
                device_code: None,
                status: "pending".into(),
            },
        );
    }
    let mut url = antigravity_authorize_url(&state_token, &pkce_challenge(&verifier));
    let (client_id, _) = antigravity_client_credentials();
    if client_id != ANTIGRAVITY_CLIENT_ID {
        url = url.replacen(ANTIGRAVITY_CLIENT_ID, &client_id, 1);
    }
    begin_loopback_login(
        &app,
        &state,
        ProviderId::Antigravity,
        51121,
        verifier,
        state_token,
        url,
    )
    .await
}

#[derive(Debug, Serialize)]
struct KimiStartInfo {
    user_code: String,
    verification_url: String,
}

#[derive(Debug, Default, Deserialize)]
struct KimiDeviceResp {
    #[serde(default)]
    user_code: String,
    #[serde(default)]
    device_code: String,
    #[serde(default)]
    verification_uri: Option<String>,
    #[serde(default)]
    verification_uri_complete: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    expires_in: Option<u64>,
    #[serde(default)]
    #[allow(dead_code)]
    interval: Option<u64>,
}

fn is_trusted_kimi_uri(uri: &str) -> bool {
    if uri.is_empty() {
        return true;
    }
    match reqwest::Url::parse(uri) {
        Ok(u) => {
            u.scheme() == "https"
                && u.host_str()
                    .map(|h| h == "kimi.com" || h.ends_with(".kimi.com"))
                    .unwrap_or(false)
        }
        Err(_) => false,
    }
}

fn kimi_identity_headers() -> Vec<(&'static str, String)> {
    vec![
        ("X-Msh-Platform", "kimi_code_cli".to_string()),
        ("X-Msh-Version", env!("CARGO_PKG_VERSION").to_string()),
        ("X-Msh-Device-Name", "OmniBar".to_string()),
        ("X-Msh-Device-Model", "OmniBar Desktop".to_string()),
    ]
}

#[tauri::command]
async fn start_kimi_login(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
) -> Result<KimiStartInfo, String> {
    let client = auth_http_client();
    let owned_headers = kimi_identity_headers();
    let headers: Vec<(&str, &str)> = owned_headers
        .iter()
        .map(|(k, v)| (*k, v.as_str()))
        .collect();
    let (status, body) = post_form(
        &client,
        "https://auth.kimi.com/api/oauth/device_authorization",
        &form_pairs(&kimi_device_authorization_payload()),
        &headers,
    )
    .await?;
    if !(200..300).contains(&status) {
        return Err(format!("Kimi device authorization HTTP {status}"));
    }
    let resp: KimiDeviceResp = serde_json::from_value(body).map_err(|e| e.to_string())?;
    if resp.user_code.is_empty() || resp.device_code.is_empty() {
        return Err("invalid device authorization response".into());
    }
    let verification_uri = resp.verification_uri.clone().unwrap_or_default();
    let verification_uri_complete = resp.verification_uri_complete.clone().unwrap_or_default();
    if !is_trusted_kimi_uri(&verification_uri) || !is_trusted_kimi_uri(&verification_uri_complete) {
        return Err("untrusted verification URL".into());
    }
    let url_to_open = if !verification_uri_complete.is_empty() {
        verification_uri_complete.clone()
    } else {
        verification_uri.clone()
    };
    if let Ok(mut map) = state.pending_auth.lock() {
        map.insert(
            ProviderId::Kimi,
            PendingAuth {
                verifier: None,
                state: None,
                device_code: Some(resp.device_code),
                status: "pending".into(),
            },
        );
    }
    // Background polling (independent of any window staying open): survives
    // the user closing Settings after approving in the browser.
    {
        let device_code = state
            .pending_auth
            .lock()
            .ok()
            .and_then(|m| m.get(&ProviderId::Kimi).and_then(|p| p.device_code.clone()));
        if let Some(device_code) = device_code {
            let st = state.inner().clone();
            let app_c = app.clone();
            let mut interval_secs = resp.interval.filter(|v| *v > 0).unwrap_or(5);
            tauri::async_runtime::spawn(async move {
                use tauri::Emitter as _;
                let deadline = tokio::time::Instant::now() + Duration::from_secs(15 * 60);
                loop {
                    if tokio::time::Instant::now() >= deadline {
                        set_pending_status(&st, ProviderId::Kimi, "failed:expired");
                        break;
                    }
                    let owned_headers = kimi_identity_headers();
                    let headers: Vec<(&str, &str)> = owned_headers
                        .iter()
                        .map(|(k, v)| (*k, v.as_str()))
                        .collect();
                    let client = auth_http_client();
                    match post_form(
                        &client,
                        "https://auth.kimi.com/api/oauth/token",
                        &form_pairs(&kimi_device_token_payload(&device_code)),
                        &headers,
                    )
                    .await
                    {
                        Ok((status, body)) if (200..300).contains(&status) => {
                            match parse_token_response(&body) {
                                Ok(tokens) => {
                                    let _ = store_tokens(&st, ProviderId::Kimi, &tokens);
                                    set_pending_status(&st, ProviderId::Kimi, "complete");
                                    let snaps = compute_snapshots(&st).await;
                                    let _ = app_c.emit("snapshots-updated", &snaps);
                                }
                                Err(_) => set_pending_status(&st, ProviderId::Kimi, "failed:api"),
                            }
                            break;
                        }
                        Ok((_, body)) => {
                            let error = body.get("error").and_then(|v| v.as_str()).unwrap_or("");
                            match error {
                                "authorization_pending" => {}
                                "slow_down" => interval_secs += 5,
                                "expired_token" => {
                                    set_pending_status(&st, ProviderId::Kimi, "failed:expired");
                                    break;
                                }
                                "access_denied" => {
                                    set_pending_status(&st, ProviderId::Kimi, "failed:denied");
                                    break;
                                }
                                _ => {
                                    set_pending_status(&st, ProviderId::Kimi, "failed:api");
                                    break;
                                }
                            }
                        }
                        Err(_) => {
                            set_pending_status(&st, ProviderId::Kimi, "failed:network");
                            break;
                        }
                    }
                    tokio::time::sleep(Duration::from_secs(interval_secs)).await;
                }
            });
        }
    }
    if !url_to_open.is_empty() {
        open_url(&url_to_open);
    }
    Ok(KimiStartInfo {
        user_code: resp.user_code,
        verification_url: url_to_open,
    })
}

#[tauri::command]
fn auth_login_status(
    state: tauri::State<'_, Arc<AppState>>,
    provider: String,
) -> Result<String, String> {
    let provider = parse_provider(&provider)?;
    let map = state.pending_auth.lock().map_err(|e| e.to_string())?;
    Ok(map
        .get(&provider)
        .map(|p| p.status.clone())
        .unwrap_or_else(|| "none".to_string()))
}

#[tauri::command]
fn cancel_login(state: tauri::State<'_, Arc<AppState>>, provider: String) -> Result<(), String> {
    let provider = parse_provider(&provider)?;
    if let Ok(mut map) = state.pending_auth.lock() {
        map.remove(&provider);
    }
    Ok(())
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
        pending_auth: Mutex::new(HashMap::new()),
    });

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_panel_positioned(app, None);
        }))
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
                        show_panel_positioned(app, None);
                    }
                    "settings" => show_window(app, "settings"),
                    "widget" => toggle_widget_window(app),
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
                        position: _click_position,
                        rect,
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        // Plain toggle: a tray click shows the panel when hidden
                        // and hides it when visible. (Gating hide on is_focused
                        // made it unreachable: clicking through the notification
                        // overflow flyout always blurs the panel first.)
                        let visible = app
                            .get_webview_window("panel")
                            .map(|w| w.is_visible().unwrap_or(false))
                            .unwrap_or(false);
                        if visible {
                            use tauri::Manager as _;
                            if let Some(w) = app.get_webview_window("panel") {
                                let _ = w.hide();
                            }
                        } else {
                            let scale = app
                                .get_webview_window("panel")
                                .and_then(|w| w.scale_factor().ok())
                                .unwrap_or(1.0);
                            let size = match rect.size {
                                tauri::Size::Physical(s) => s,
                                tauri::Size::Logical(s) => tauri::PhysicalSize {
                                    width: (s.width * scale) as u32,
                                    height: (s.height * scale) as u32,
                                },
                            };
                            let rect_pos = match rect.position {
                                tauri::Position::Physical(p) => tauri::PhysicalPosition {
                                    x: p.x as f64,
                                    y: p.y as f64,
                                },
                                tauri::Position::Logical(p) => tauri::PhysicalPosition {
                                    x: p.x * scale,
                                    y: p.y * scale,
                                },
                            };
                            // Anchor on the icon rect itself, not the click point.
                            show_panel_positioned(app, Some((rect_pos, size)));
                        }
                    }
                })
                .build(app)?;
            // The tray icon must outlive setup(): dropping the handle unregisters it.
            std::mem::forget(tray);

            // Per-surface startup visibility (configured separately in Settings).
            let startup = current_settings(&state);
            if startup.widget_on_startup {
                toggle_widget_window(app.handle());
            }
            if startup.panel_on_startup {
                show_panel_positioned(app.handle(), None);
            }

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
            get_history,
            start_claude_login,
            complete_claude_login,
            start_codex_login,
            start_antigravity_login,
            start_kimi_login,
            auth_login_status,
            cancel_login,
            toggle_widget,
            list_fonts
        ])
        .run(tauri::generate_context!())
        .expect("error while running OmniBar");
}
