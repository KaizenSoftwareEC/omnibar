use super::{set_pending_status, PKCE_ALPHABET};
use crate::http::{auth_http_client, open_url, post_json, random_from, store_tokens_for};
use crate::pipeline::compute_snapshots_fresh;
use crate::state::{AppState, PendingAuth};
use core::auth::{claude_authorize_url, claude_code_payload, parse_token_response, pkce_challenge};
use core::ProviderId;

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
