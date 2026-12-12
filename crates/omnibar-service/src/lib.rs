//! OmniBar platform-agnostic backend service (S6/T8).
//!
//! Settings persistence, OS-vault secret store, provider fetch/resolve
//! pipeline, token refresh and usage history — extracted from the Tauri
//! shell (`src-tauri/src/main.rs`) so the GPUI shell consumes the exact
//! same backend. Tauri commands, tray and window management stay in the
//! Tauri crate as thin adapters over this service.
//!
//! Security model unchanged: secrets live in the OS credential vault
//! behind [`SecretStore`], snapshots handed out are sanitized
//! ([`ProviderSnapshot`]), and nothing secret is logged or serialized.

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
use std::path::{Path, PathBuf};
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
    pub fn normalized(mut self) -> Self {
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

    pub fn load(path: &PathBuf) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<AppSettings>(&s).ok())
            .unwrap_or_default()
            .normalized()
    }

    pub fn save(&self, path: &PathBuf) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let body = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, body).map_err(|e| e.to_string())
    }
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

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
    pub cache: Mutex<HashMap<ProviderId, ProviderSnapshot>>,
    pub settings: Mutex<AppSettings>,
    pub settings_path: Mutex<Option<PathBuf>>,
    pub history: Mutex<Vec<UsageSample>>,
    pub history_path: Mutex<Option<PathBuf>>,
    /// In-flight browser login flows, keyed by provider.
    pub pending_auth: Mutex<HashMap<ProviderId, PendingAuth>>,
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
pub fn record_samples(state: &AppState, snap: &ProviderSnapshot) {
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

pub fn current_settings(state: &AppState) -> AppSettings {
    state.settings.lock().map(|s| s.clone()).unwrap_or_default()
}

pub fn persist_settings(state: &AppState, settings: &AppSettings) -> Result<(), String> {
    let path = state.settings_path.lock().ok().and_then(|p| p.clone());
    match path {
        Some(p) => settings.save(&p),
        None => Ok(()), // setup() has not resolved the config dir yet
    }
}

pub fn empty_snapshot(
    provider: ProviderId,
    status: SnapshotStatus,
    detail: &str,
) -> ProviderSnapshot {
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
pub fn login_hint(provider: ProviderId) -> &'static str {
    match provider {
        ProviderId::Claude => "detail.loginClaude",
        ProviderId::Codex => "detail.loginCodex",
        ProviderId::Kimi => "detail.loginKimi",
        ProviderId::Antigravity => "detail.loginAntigravity",
    }
}

#[derive(Debug)]
pub enum FetchError {
    AuthExpired,
    RateLimited(Option<u64>),
    /// (i18n key, optional interpolation value) — never token/response body.
    Unavailable(&'static str, Option<i64>),
}

pub async fn fetch_live(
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
pub async fn fetch_antigravity_plan(
    client: &reqwest::Client,
    token: &str,
) -> Result<String, String> {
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

pub fn retry_after_secs(resp: &reqwest::Response) -> Option<u64> {
    resp.headers()
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
}

pub fn random_from(alphabet: &str, len: usize) -> String {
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

pub fn open_url(url: &str) {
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

pub fn form_pairs(v: &Value) -> Vec<(String, String)> {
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

pub fn auth_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent("OmniBar/0.1.0")
        .build()
        .unwrap_or_default()
}

pub async fn post_form(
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

pub async fn post_json(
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

pub fn store_tokens(
    state: &AppState,
    provider: ProviderId,
    tokens: &TokenSet,
) -> Result<(), String> {
    let secret = serde_json::to_string(tokens).map_err(|e| e.to_string())?;
    state
        .store
        .set(provider, "default", &secret)
        .map_err(|e| e.to_string())
}

/// Antigravity OAuth client with env overrides (ANTIGRAVITY_OAUTH_CLIENT_ID/SECRET).
pub fn antigravity_client_credentials() -> (String, String) {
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

pub fn antigravity_refresh_payload_env(refresh_token: &str) -> Value {
    let (id, secret) = antigravity_client_credentials();
    serde_json::json!({
        "grant_type": "refresh_token",
        "refresh_token": refresh_token,
        "client_id": id,
        "client_secret": secret,
    })
}

pub fn antigravity_code_payload_env(code: &str, verifier: &str) -> Value {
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
pub async fn refresh_provider(
    provider: ProviderId,
    refresh_token: &str,
) -> Result<TokenSet, String> {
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

pub fn snapshot_from_error(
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

pub fn accept_snapshot(state: &AppState, snap: ProviderSnapshot) -> ProviderSnapshot {
    if let Ok(mut cache) = state.cache.lock() {
        cache.insert(snap.provider, snap.clone());
    }
    record_samples(state, &snap);
    snap
}

/// One provider's snapshot: live fetch, one refresh-token retry on 401/403,
/// then last-known-good stale data on transient failures.
pub async fn resolve_snapshot(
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

pub async fn compute_snapshots(state: &AppState) -> Vec<ProviderSnapshot> {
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

impl AppState {
    /// Empty state; call [`AppState::load_from_config_dir`] once the OS
    /// config dir is known (Tauri setup hook / GPUI startup).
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
    /// and load both (moved from the Tauri setup hook, same files).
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

pub fn parse_provider(s: &str) -> Result<ProviderId, String> {
    match s.to_ascii_lowercase().as_str() {
        "antigravity" => Ok(ProviderId::Antigravity),
        "claude" => Ok(ProviderId::Claude),
        "codex" => Ok(ProviderId::Codex),
        "kimi" => Ok(ProviderId::Kimi),
        other => Err(format!("unknown provider: {other}")),
    }
}

/// Merge-update patch for [`settings_update`] (shared by shell adapters).
#[derive(Debug, Default)]
pub struct SettingsPatch {
    pub language: Option<String>,
    pub theme: Option<String>,
    pub font: Option<String>,
    pub mono_font: Option<String>,
    pub refresh_interval_minutes: Option<u64>,
    pub alert_threshold_percent: Option<f64>,
    pub widget_on_startup: Option<bool>,
    pub panel_on_startup: Option<bool>,
}

/// Merge-update persisted settings (moved from the Tauri `update_settings`
/// command). Shells own side effects (events, tray rebuilds).
pub fn settings_update(state: &AppState, patch: SettingsPatch) -> Result<AppSettings, String> {
    let mut updated = current_settings(state);
    if let Some(language) = patch.language {
        if !matches!(language.as_str(), "en" | "es") {
            return Err(format!("unsupported language: {language}"));
        }
        updated.language = language;
    }
    if let Some(theme) = patch.theme {
        updated.theme = theme;
    }
    if let Some(font) = patch.font {
        updated.font = font;
    }
    if let Some(mono_font) = patch.mono_font {
        updated.mono_font = mono_font;
    }
    if let Some(refresh_interval_minutes) = patch.refresh_interval_minutes {
        updated.refresh_interval_minutes = refresh_interval_minutes;
    }
    if let Some(alert_threshold_percent) = patch.alert_threshold_percent {
        updated.alert_threshold_percent = alert_threshold_percent;
    }
    if let Some(widget_on_startup) = patch.widget_on_startup {
        updated.widget_on_startup = widget_on_startup;
    }
    if let Some(panel_on_startup) = patch.panel_on_startup {
        updated.panel_on_startup = panel_on_startup;
    }
    let updated = updated.normalized();
    if let Ok(mut guard) = state.settings.lock() {
        *guard = updated.clone();
    }
    persist_settings(state, &updated)?;
    Ok(updated)
}

// --- Login flows (moved from the Tauri shell in T9; shells only adapt
// commands/events around these). Secrets stay write-only in the vault.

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

pub fn start_claude_login(state: &AppState) -> Result<String, String> {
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

pub async fn complete_claude_login(state: &AppState, code: String) -> Result<(), String> {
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
    let _ = compute_snapshots(state).await;
    Ok(())
}

/// Shared loopback OAuth callback: binds 127.0.0.1:<port>, waits up to 5 min
/// for the provider redirect, then exchanges the code for tokens.
pub async fn begin_loopback_login(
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
    tokio::spawn(async move {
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
                let _ = compute_snapshots(&st).await;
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

pub async fn start_codex_login(state: &Arc<AppState>) -> Result<String, String> {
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
    begin_loopback_login(state, ProviderId::Codex, 1455, verifier, state_token, url).await
}

/// Antigravity login: Google loopback flow on the official client's port.
/// Uses the public installed-app OAuth client (env-overridable, see
/// antigravity_client_credentials). No agy/Antigravity install required.
pub async fn start_antigravity_login(state: &Arc<AppState>) -> Result<String, String> {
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
        state,
        ProviderId::Antigravity,
        51121,
        verifier,
        state_token,
        url,
    )
    .await
}

#[derive(Debug, Serialize)]
pub struct KimiStartInfo {
    pub user_code: String,
    pub verification_url: String,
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

pub async fn start_kimi_login(state: &Arc<AppState>) -> Result<KimiStartInfo, String> {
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
            let st = (*state).clone();
            let mut interval_secs = resp.interval.filter(|v| *v > 0).unwrap_or(5);
            tokio::spawn(async move {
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
                                    let _ = compute_snapshots(&st).await;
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

pub fn auth_login_status(state: &AppState, provider: String) -> Result<String, String> {
    let provider = parse_provider(&provider)?;
    let map = state.pending_auth.lock().map_err(|e| e.to_string())?;
    Ok(map
        .get(&provider)
        .map(|p| p.status.clone())
        .unwrap_or_else(|| "none".to_string()))
}

pub fn cancel_login(state: &AppState, provider: String) -> Result<(), String> {
    let provider = parse_provider(&provider)?;
    if let Ok(mut map) = state.pending_auth.lock() {
        map.remove(&provider);
    }
    Ok(())
}

// --- Installed font families (moved from the Tauri shell in T9).

pub fn list_fonts() -> Vec<String> {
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
