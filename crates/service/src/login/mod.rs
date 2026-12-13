//! Own-login flows per provider (browser loopback, paste-code, device
//! polling). Pending state lives in `AppState`; shells poll
//! `auth_login_status` and react to completion.

use crate::http::{
    antigravity_code_payload_env, auth_http_client, form_pairs, open_url, post_form,
    store_tokens_for,
};
use crate::pipeline::{compute_snapshots_fresh, parse_provider};
use crate::state::{AppState, PendingAuth};
use core::auth::{codex_code_payload, parse_token_response};
use core::ProviderId;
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

mod antigravity;
mod claude;
mod codex;
mod kimi;

pub use antigravity::start_antigravity_login;
pub use claude::{complete_claude_login, start_claude_login};
pub use codex::start_codex_login;
pub use kimi::{start_kimi_login, KimiStartInfo};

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
    use super::kimi::is_trusted_kimi_uri;
    use crate::http::{kimi_api_base, kimi_auth_base};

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
