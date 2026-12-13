//! Provider HTTP + token refresh helpers (no secrets in logs or errors).

use crate::state::AppState;
use core::auth::{
    claude_refresh_payload, codex_refresh_payload, kimi_refresh_payload, parse_token_response,
    TokenSet, ANTIGRAVITY_CLIENT_ID, ANTIGRAVITY_CLIENT_SECRET,
};
use core::{ProviderId, SecretStore};
use serde_json::Value;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) fn retry_after_secs(resp: &reqwest::Response) -> Option<u64> {
    resp.headers()
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
}

pub(crate) fn random_from(alphabet: &str, len: usize) -> String {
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

pub(crate) fn open_url(url: &str) {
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

pub(crate) fn form_pairs(v: &Value) -> Vec<(String, String)> {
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

pub(crate) fn auth_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent("OmniBar/0.1.0")
        .build()
        .unwrap_or_default()
}

/// Percent-encode one form component (`application/x-www-form-urlencoded`).
fn form_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub(crate) async fn post_form(
    client: &reqwest::Client,
    url: &str,
    pairs: &[(String, String)],
    headers: &[(&str, &str)],
) -> Result<(u16, Value), String> {
    // reqwest 0.13 dropped RequestBuilder::form; encode the body ourselves
    // (pairs come from the OAuth payload builders, plain key/value data).
    let body = pairs
        .iter()
        .map(|(k, v)| format!("{}={}", form_component(k), form_component(v)))
        .collect::<Vec<_>>()
        .join("&");
    let mut req = client
        .post(url)
        .header("Accept", "application/json")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let resp = req.send().await.map_err(|_| "network error".to_string())?;
    let status = resp.status().as_u16();
    let body = resp.json::<Value>().await.unwrap_or(Value::Null);
    Ok((status, body))
}

pub(crate) async fn post_json(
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

pub(crate) fn store_tokens(
    state: &AppState,
    provider: ProviderId,
    tokens: &TokenSet,
) -> Result<(), String> {
    // Stamp the absolute expiry at store time so later reads can warn about
    // credentials nearing expiry (ROADMAP §1). Relative `expires_in_secs`
    // alone cannot be turned back into a deadline.
    let mut stamped = tokens.clone();
    if stamped.expires_at_unix.is_none() {
        if let Some(ttl) = stamped.expires_in_secs {
            stamped.expires_at_unix =
                Some(crate::pipeline::now_unix().saturating_add(ttl.min(i64::MAX as u64) as i64));
        }
    }
    let secret = serde_json::to_string(&stamped).map_err(|e| e.to_string())?;
    state
        .store
        .set(provider, "default", &secret)
        .map_err(|e| e.to_string())
}

/// Antigravity OAuth client with env overrides (ANTIGRAVITY_OAUTH_CLIENT_ID/SECRET).
pub(crate) fn antigravity_client_credentials() -> (String, String) {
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

pub(crate) fn antigravity_refresh_payload_env(refresh_token: &str) -> Value {
    let (id, secret) = antigravity_client_credentials();
    serde_json::json!({
        "grant_type": "refresh_token",
        "refresh_token": refresh_token,
        "client_id": id,
        "client_secret": secret,
    })
}

pub(crate) fn antigravity_code_payload_env(code: &str, verifier: &str) -> Value {
    let (id, secret) = antigravity_client_credentials();
    serde_json::json!({
        "grant_type": "authorization_code",
        "code": code,
        "client_id": id,
        "client_secret": secret,
        "redirect_uri": core::auth::ANTIGRAVITY_REDIRECT_URI,
        "code_verifier": verifier,
    })
}

/// Kimi auth host by region: international (.ai) vs China (.com). The
/// device flow, token endpoint, and client id are identical on both.
pub(crate) fn kimi_auth_base(international: bool) -> &'static str {
    if international {
        "https://auth.kimi.ai"
    } else {
        "https://auth.kimi.com"
    }
}

/// Kimi data API host by region (same split as the auth host).
pub(crate) fn kimi_api_base(international: bool) -> &'static str {
    if international {
        "https://api.kimi.ai"
    } else {
        "https://api.kimi.com"
    }
}

/// Exchange a refresh token for a fresh TokenSet (Claude/Kimi/Codex endpoints).
/// Providers that do not return a new refresh token keep the previous one.
pub(crate) async fn refresh_provider(
    provider: ProviderId,
    refresh_token: &str,
    kimi_auth_base_url: &str,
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
                &format!("{kimi_auth_base_url}/api/oauth/token"),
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
