use super::{ANTIGRAVITY_CLIENT_ID, ANTIGRAVITY_CLIENT_SECRET};
use serde_json::Value;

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
