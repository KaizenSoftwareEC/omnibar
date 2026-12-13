//! Own-login flows per provider (browser loopback, paste-code, device
//! polling). Pending state lives in `AppState`; shells poll
//! `auth_login_status` and react to completion.

use crate::http::{
    antigravity_client_credentials, antigravity_code_payload_env, auth_http_client, form_pairs,
    kimi_auth_base, open_url, post_form, post_json, random_from, store_tokens_for,
};
use crate::pipeline::{compute_snapshots_fresh, parse_provider};
use crate::settings::current_settings;
use crate::state::{AppState, PendingAuth};
use core::auth::{
    antigravity_authorize_url, claude_authorize_url, claude_code_payload, codex_authorize_url,
    codex_code_payload, kimi_device_authorization_payload, kimi_device_token_payload,
    parse_token_response, pkce_challenge, ANTIGRAVITY_CLIENT_ID,
};
use core::ProviderId;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

fn set_pending_status(state: &AppState, provider: ProviderId, account_id: &str, status: &str) {
    let key = (provider, account_id.to_string());
    if let Ok(mut map) = state.pending_auth.lock() {
        match map.get_mut(&key) {
            Some(p) => p.status = status.to_string(),
            None => {
                map.insert(
                    key,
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

pub fn start_claude_login(state: &AppState, account_id: &str) -> Result<String, String> {
    let verifier = random_from(PKCE_ALPHABET, 64);
    let state_token = random_from(PKCE_ALPHABET, 32);
    let url = claude_authorize_url(&state_token, &pkce_challenge(&verifier));
    if let Ok(mut map) = state.pending_auth.lock() {
        map.insert(
            (ProviderId::Claude, account_id.to_string()),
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

pub async fn complete_claude_login(
    state: &AppState,
    account_id: &str,
    code: String,
) -> Result<(), String> {
    let pending = {
        let map = state.pending_auth.lock().map_err(|e| e.to_string())?;
        map.get(&(ProviderId::Claude, account_id.to_string()))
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
        set_pending_status(&state, ProviderId::Claude, account_id, "failed:api");
        return Err(format!("Claude token exchange HTTP {status}"));
    }
    let tokens = parse_token_response(&body)?;
    store_tokens_for(&state, ProviderId::Claude, account_id, &tokens)?;
    if let Ok(mut map) = state.pending_auth.lock() {
        map.remove(&(ProviderId::Claude, account_id.to_string()));
    }
    let _ = compute_snapshots_fresh(state).await;
    Ok(())
}

/// Shared loopback OAuth callback: binds 127.0.0.1:<port>, waits up to 5 min
/// for the provider redirect, then exchanges the code for tokens.
pub(crate) async fn begin_loopback_login(
    state: &Arc<AppState>,
    provider: ProviderId,
    account_id: &str,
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
    let account_id = account_id.to_string();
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
            store_tokens_for(&st, provider, &account_id, &tokens)?;
            Ok::<(), String>(())
        };
        match run.await {
            Ok(()) => {
                set_pending_status(&st, provider, &account_id, "complete");
                let _ = compute_snapshots_fresh(&st).await;
            }
            Err(reason) => set_pending_status(
                &st,
                provider,
                &account_id,
                &format!("failed:{}", reason.chars().take(80).collect::<String>()),
            ),
        }
    });
    Ok(url)
}

pub async fn start_codex_login(state: &Arc<AppState>, account_id: &str) -> Result<String, String> {
    let verifier = random_from(PKCE_ALPHABET, 64);
    let state_token = random_from(PKCE_ALPHABET, 32);
    if let Ok(mut map) = state.pending_auth.lock() {
        map.insert(
            (ProviderId::Codex, account_id.to_string()),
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
        state,
        ProviderId::Codex,
        account_id,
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
pub async fn start_antigravity_login(
    state: &Arc<AppState>,
    account_id: &str,
) -> Result<String, String> {
    let verifier = random_from(PKCE_ALPHABET, 64);
    let state_token = random_from(PKCE_ALPHABET, 32);
    if let Ok(mut map) = state.pending_auth.lock() {
        map.insert(
            (ProviderId::Antigravity, account_id.to_string()),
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
        account_id,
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
                    .map(|h| {
                        h == "kimi.com"
                            || h.ends_with(".kimi.com")
                            || h == "kimi.ai"
                            || h.ends_with(".kimi.ai")
                    })
                    .unwrap_or(false)
        }
        Err(_) => false,
    }
}

/// Persistent per-install device id (generated once, stored in
/// settings): the official CLI sends one every request, and without
/// it Kimi cannot associate logins with a known device.
fn ensure_kimi_device_id(state: &AppState) -> String {
    if let Some(id) = crate::settings::current_settings(state)
        .device_id
        .filter(|s| !s.trim().is_empty())
    {
        return id;
    }
    let hex = random_from("0123456789abcdef", 32);
    let id = format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    );
    let _ = crate::settings::settings_update(
        state,
        crate::settings::SettingsPatch {
            device_id: Some(Some(id.clone())),
            ..Default::default()
        },
    );
    id
}

fn kimi_identity_headers(device_id: &str) -> Vec<(&'static str, String)> {
    vec![
        ("X-Msh-Platform", "kimi_code_cli".to_string()),
        ("X-Msh-Version", env!("CARGO_PKG_VERSION").to_string()),
        ("X-Msh-Device-Name", "OmniBar".to_string()),
        ("X-Msh-Device-Model", "OmniBar Desktop".to_string()),
        ("X-Msh-Device-Id", device_id.to_string()),
    ]
}

pub async fn start_kimi_login(
    state: &Arc<AppState>,
    account_id: &str,
) -> Result<KimiStartInfo, String> {
    let auth_base = kimi_auth_base(current_settings(state).kimi_international).to_string();
    let client = auth_http_client();
    let device_id = ensure_kimi_device_id(state);
    let owned_headers = kimi_identity_headers(&device_id);
    let headers: Vec<(&str, &str)> = owned_headers
        .iter()
        .map(|(k, v)| (*k, v.as_str()))
        .collect();
    let (status, body) = post_form(
        &client,
        &format!("{auth_base}/api/oauth/device_authorization"),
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
            (ProviderId::Kimi, account_id.to_string()),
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
        let device_code = state.pending_auth.lock().ok().and_then(|m| {
            m.get(&(ProviderId::Kimi, account_id.to_string()))
                .and_then(|p| p.device_code.clone())
        });
        if let Some(device_code) = device_code {
            let st = (*state).clone();
            let account_id = account_id.to_string();
            let device_id = device_id.clone();
            let mut interval_secs = resp.interval.filter(|v| *v > 0).unwrap_or(5);
            tokio::spawn(async move {
                tracing::info!(auth_base = %auth_base, "kimi device poll started");
                let deadline = tokio::time::Instant::now() + Duration::from_secs(15 * 60);
                loop {
                    if tokio::time::Instant::now() >= deadline {
                        set_pending_status(&st, ProviderId::Kimi, &account_id, "failed:expired");
                        break;
                    }
                    let owned_headers = kimi_identity_headers(&device_id);
                    let headers: Vec<(&str, &str)> = owned_headers
                        .iter()
                        .map(|(k, v)| (*k, v.as_str()))
                        .collect();
                    let client = auth_http_client();
                    match post_form(
                        &client,
                        &format!("{auth_base}/api/oauth/token"),
                        &form_pairs(&kimi_device_token_payload(&device_code)),
                        &headers,
                    )
                    .await
                    {
                        Ok((status, body)) if (200..300).contains(&status) => {
                            match parse_token_response(&body) {
                                Ok(tokens) => {
                                    let has_refresh = tokens.refresh_token.is_some();
                                    if let Err(e) = store_tokens_for(
                                        &st,
                                        ProviderId::Kimi,
                                        &account_id,
                                        &tokens,
                                    ) {
                                        tracing::error!(error = %e, "kimi token store failed");
                                    } else {
                                        tracing::info!(has_refresh, "kimi device login complete");
                                    }
                                    set_pending_status(
                                        &st,
                                        ProviderId::Kimi,
                                        &account_id,
                                        "complete",
                                    );
                                    let _ = compute_snapshots_fresh(&st).await;
                                }
                                Err(e) => {
                                    tracing::warn!(error = %e, "kimi token response parse failed");
                                    set_pending_status(
                                        &st,
                                        ProviderId::Kimi,
                                        &account_id,
                                        "failed:api",
                                    )
                                }
                            }
                            break;
                        }
                        Ok((http_status, body)) => {
                            let error = body.get("error").and_then(|v| v.as_str()).unwrap_or("");
                            if error != "authorization_pending" && error != "slow_down" {
                                tracing::warn!(
                                    status = http_status,
                                    error,
                                    "kimi device poll rejected"
                                );
                            }
                            match error {
                                "authorization_pending" => {}
                                "slow_down" => interval_secs += 5,
                                "expired_token" => {
                                    set_pending_status(
                                        &st,
                                        ProviderId::Kimi,
                                        &account_id,
                                        "failed:expired",
                                    );
                                    break;
                                }
                                "access_denied" => {
                                    set_pending_status(
                                        &st,
                                        ProviderId::Kimi,
                                        &account_id,
                                        "failed:denied",
                                    );
                                    break;
                                }
                                _ => {
                                    set_pending_status(
                                        &st,
                                        ProviderId::Kimi,
                                        &account_id,
                                        "failed:api",
                                    );
                                    break;
                                }
                            }
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, "kimi device poll network error");
                            set_pending_status(
                                &st,
                                ProviderId::Kimi,
                                &account_id,
                                "failed:network",
                            );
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

pub fn auth_login_status(
    state: &AppState,
    provider: String,
    account: String,
) -> Result<String, String> {
    let provider = parse_provider(&provider)?;
    let map = state.pending_auth.lock().map_err(|e| e.to_string())?;
    Ok(map
        .get(&(provider, account))
        .map(|p| p.status.clone())
        .unwrap_or_else(|| "none".to_string()))
}

pub fn cancel_login(state: &AppState, provider: String, account: String) -> Result<(), String> {
    let provider = parse_provider(&provider)?;
    if let Ok(mut map) = state.pending_auth.lock() {
        map.remove(&(provider, account));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{is_trusted_kimi_uri, kimi_auth_base};
    use crate::http::kimi_api_base;

    #[test]
    fn kimi_region_bases() {
        assert_eq!(kimi_auth_base(false), "https://auth.kimi.com");
        assert_eq!(kimi_auth_base(true), "https://auth.kimi.ai");
        assert_eq!(kimi_api_base(false), "https://api.kimi.com");
        assert_eq!(kimi_api_base(true), "https://api.kimi.ai");
    }

    #[test]
    fn trusted_kimi_uris_both_regions() {
        assert!(is_trusted_kimi_uri(
            "https://www.kimi.com/code/authorize_device"
        ));
        assert!(is_trusted_kimi_uri(
            "https://www.kimi.ai/code/authorize_device?user_code=X"
        ));
        assert!(is_trusted_kimi_uri("https://auth.kimi.ai/"));
        assert!(!is_trusted_kimi_uri("https://kimi.com.evil.com/phish"));
        assert!(!is_trusted_kimi_uri("https://notkimi.com/phish"));
        assert!(!is_trusted_kimi_uri("http://www.kimi.ai/phish"));
        // Empty means "server sent no URI" — tolerated by design (the
        // caller only opens non-empty URLs after this check).
        assert!(is_trusted_kimi_uri(""));
    }
}
