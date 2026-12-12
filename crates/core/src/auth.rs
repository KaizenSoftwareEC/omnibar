//! Own-auth helpers (S3): OmniBar logs in BY ITSELF — no official CLI needed.
//!
//! Verified from reference implementations: Kimi device OAuth payloads and
//! the Claude refresh-token endpoint/field names. The Claude/Codex browser
//! authorize URLs use the public client registrations of their official
//! clients; the full browser completion flow still needs verification with a
//! real account before release (tracked as T4 in odd/tasks/omnibar.md), so
//! those builders are isolated here for one-place correction.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// Claude Code's public OAuth client id (also used by reference quota tools).
pub const CLAUDE_CLIENT_ID: &str = "9d1c250a-e61b-44d9-88ed-5944d1962f5e";
/// Kimi Code OAuth client id (device flow, from KimiCodeBar-Windows).
pub const KIMI_CLIENT_ID: &str = "17e5f671-d194-4dfb-9706-5516cb48c098";
/// Codex CLI public OAuth client id.
pub const CODEX_CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
/// Antigravity public installed-app OAuth client (the same client id/secret
/// shipped in Google's Antigravity app and mirrored by open-source clients;
/// installed-app secrets are not confidential per Google's OAuth model).
/// Callers may override both via ANTIGRAVITY_OAUTH_CLIENT_ID/SECRET env vars.
pub const ANTIGRAVITY_CLIENT_ID: &str =
    "1071006060591-tmhssin2h21lcre235vtolojh4g403ep.apps.googleusercontent.com";
pub const ANTIGRAVITY_CLIENT_SECRET: &str = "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";
pub const ANTIGRAVITY_REDIRECT_URI: &str = "http://localhost:51121/oauth-callback";
pub const ANTIGRAVITY_SCOPES: &str = "https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/userinfo.email https://www.googleapis.com/auth/userinfo.profile https://www.googleapis.com/auth/cclog https://www.googleapis.com/auth/experimentsandconfigs";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenSet {
    pub access_token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_in_secs: Option<u64>,
    /// Absolute expiry (unix secs) stamped when the set is stored; legacy
    /// vault entries without it simply have no derivable expiry.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub expires_at_unix: Option<i64>,
}

/// A stored vault secret, normalized: pasted raw tokens/API keys become an
/// access-only credential; login flows store TokenSet JSON (with refresh).
#[derive(Debug, Clone, PartialEq)]
pub struct StoredCredential {
    pub access_token: String,
    pub refresh_token: Option<String>,
    /// Absolute expiry (unix secs) when the vault entry carries one; pasted
    /// raw keys and legacy entries have none.
    pub expires_at_unix: Option<i64>,
}

pub fn parse_stored_secret(secret: &str) -> StoredCredential {
    let trimmed = secret.trim();
    if trimmed.starts_with('{') {
        if let Ok(tokens) = serde_json::from_str::<TokenSet>(trimmed) {
            if !tokens.access_token.is_empty() {
                let refresh = tokens.refresh_token.filter(|r| !r.is_empty());
                return StoredCredential {
                    access_token: tokens.access_token,
                    refresh_token: refresh,
                    expires_at_unix: tokens.expires_at_unix,
                };
            }
        }
    }
    StoredCredential {
        access_token: trimmed.to_string(),
        refresh_token: None,
        expires_at_unix: None,
    }
}

pub fn parse_token_response(v: &Value) -> Result<TokenSet, String> {
    let access = v
        .get("access_token")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "token response: missing access_token".to_string())?;
    Ok(TokenSet {
        access_token: access.to_string(),
        refresh_token: v
            .get("refresh_token")
            .and_then(|x| x.as_str())
            .map(str::to_string),
        expires_in_secs: v.get("expires_in").and_then(|x| x.as_u64()),
        expires_at_unix: None,
    })
}

/// PKCE S256: BASE64URL(SHA256(verifier)) without padding.
pub fn pkce_challenge(verifier: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(hasher.finalize())
}

fn urlenc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn query(params: &[(&str, &str)]) -> String {
    params
        .iter()
        .map(|(k, v)| format!("{}={}", urlenc(k), urlenc(v)))
        .collect::<Vec<_>>()
        .join("&")
}

// ---------------------------------------------------------------------------
// Claude (experimental builder — verify live before release, see module doc)
// ---------------------------------------------------------------------------

pub fn claude_authorize_url(state: &str, code_challenge: &str) -> String {
    format!(
        "https://claude.com/cai/oauth/authorize?{}",
        query(&[
            ("code", "true"),
            ("client_id", CLAUDE_CLIENT_ID),
            ("response_type", "code"),
            ("redirect_uri", "https://platform.claude.com/oauth/code/callback"),
            (
                "scope",
                "user:profile user:inference user:sessions:claude_code user:mcp_servers user:file_upload",
            ),
            ("code_challenge", code_challenge),
            ("code_challenge_method", "S256"),
            ("state", state),
        ])
    )
}

/// Authorization-code exchange payload for the manual paste-the-code flow.
pub fn claude_code_payload(code: &str, code_verifier: &str) -> Value {
    json!({
        "grant_type": "authorization_code",
        "code": code,
        "client_id": CLAUDE_CLIENT_ID,
        "redirect_uri": "https://platform.claude.com/oauth/code/callback",
        "code_verifier": code_verifier,
    })
}

/// POST https://platform.claude.com/v1/oauth/token (verified shape).
pub fn claude_refresh_payload(refresh_token: &str) -> Value {
    json!({
        "grant_type": "refresh_token",
        "refresh_token": refresh_token,
        "client_id": CLAUDE_CLIENT_ID,
    })
}

// ---------------------------------------------------------------------------
// Codex (experimental builder — verify live before release, see module doc)
// ---------------------------------------------------------------------------

pub fn codex_authorize_url(state: &str, code_challenge: &str) -> String {
    format!(
        "https://auth.openai.com/oauth/authorize?{}",
        query(&[
            ("client_id", CODEX_CLIENT_ID),
            ("response_type", "code"),
            ("redirect_uri", "http://localhost:1455/auth/callback"),
            ("scope", "openid profile email offline_access"),
            ("code_challenge", code_challenge),
            ("code_challenge_method", "S256"),
            ("state", state),
            ("id_token_add_organizations", "true"),
            ("codex_cli_simplified_flow", "true"),
        ])
    )
}

pub fn codex_code_payload(code: &str, code_verifier: &str) -> Value {
    json!({
        "grant_type": "authorization_code",
        "code": code,
        "client_id": CODEX_CLIENT_ID,
        "redirect_uri": "http://localhost:1455/auth/callback",
        "code_verifier": code_verifier,
    })
}

pub fn codex_refresh_payload(refresh_token: &str) -> Value {
    json!({
        "grant_type": "refresh_token",
        "refresh_token": refresh_token,
        "client_id": CODEX_CLIENT_ID,
    })
}

// ---------------------------------------------------------------------------
// Antigravity (Google loopback flow — same client/redirect the official
// Antigravity app uses; verified against opencode-antigravity-auth sources)
// ---------------------------------------------------------------------------

pub fn antigravity_authorize_url(state: &str, code_challenge: &str) -> String {
    format!(
        "https://accounts.google.com/o/oauth2/v2/auth?{}",
        query(&[
            ("client_id", ANTIGRAVITY_CLIENT_ID),
            ("response_type", "code"),
            ("redirect_uri", ANTIGRAVITY_REDIRECT_URI),
            ("scope", ANTIGRAVITY_SCOPES),
            ("code_challenge", code_challenge),
            ("code_challenge_method", "S256"),
            ("state", state),
            ("access_type", "offline"),
            ("prompt", "consent"),
        ])
    )
}

pub fn antigravity_code_payload(code: &str, code_verifier: &str) -> Value {
    json!({
        "grant_type": "authorization_code",
        "code": code,
        "client_id": ANTIGRAVITY_CLIENT_ID,
        "client_secret": ANTIGRAVITY_CLIENT_SECRET,
        "redirect_uri": ANTIGRAVITY_REDIRECT_URI,
        "code_verifier": code_verifier,
    })
}

pub fn antigravity_refresh_payload(refresh_token: &str) -> Value {
    json!({
        "grant_type": "refresh_token",
        "refresh_token": refresh_token,
        "client_id": ANTIGRAVITY_CLIENT_ID,
        "client_secret": ANTIGRAVITY_CLIENT_SECRET,
    })
}

// ---------------------------------------------------------------------------
// Kimi device OAuth (verified payloads; the only fully CLI-free login)
// ---------------------------------------------------------------------------

pub fn kimi_device_authorization_payload() -> Value {
    json!({ "client_id": KIMI_CLIENT_ID })
}

pub fn kimi_device_token_payload(device_code: &str) -> Value {
    json!({
        "client_id": KIMI_CLIENT_ID,
        "device_code": device_code,
        "grant_type": "urn:ietf:params:oauth:grant-type:device_code",
    })
}

pub fn kimi_refresh_payload(refresh_token: &str) -> Value {
    json!({
        "client_id": KIMI_CLIENT_ID,
        "grant_type": "refresh_token",
        "refresh_token": refresh_token,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_is_base64url_sha256() {
        // RFC 7636 appendix B test vector.
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn authorize_urls_carry_client_and_pkce() {
        let c = claude_authorize_url("st", "CH");
        assert!(c.starts_with("https://claude.com/cai/oauth/authorize?"));
        assert!(c.contains(CLAUDE_CLIENT_ID));
        assert!(c.contains("code_challenge_method=S256"));
        let x = codex_authorize_url("st", "CH");
        assert!(x.starts_with("https://auth.openai.com/oauth/authorize?"));
        assert!(x.contains(CODEX_CLIENT_ID));
        assert!(x.contains("localhost%3A1455"));
    }

    #[test]
    fn kimi_payloads_match_device_flow() {
        assert_eq!(
            kimi_device_authorization_payload()["client_id"],
            KIMI_CLIENT_ID
        );
        let poll = kimi_device_token_payload("DC");
        assert_eq!(poll["device_code"], "DC");
        assert!(poll["grant_type"].as_str().unwrap().contains("device_code"));
    }

    #[test]
    fn antigravity_authorize_url_carries_loopback_pkce() {
        let u = antigravity_authorize_url("st", "CH");
        assert!(u.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
        assert!(u.contains(ANTIGRAVITY_CLIENT_ID));
        assert!(u.contains("localhost%3A51121%2Foauth-callback"));
        assert!(u.contains("cloud-platform"));
        assert!(u.contains("access_type=offline"));
        let code = antigravity_code_payload("CODE", "VER");
        assert_eq!(code["grant_type"], "authorization_code");
        assert_eq!(code["code_verifier"], "VER");
        assert_eq!(code["redirect_uri"], ANTIGRAVITY_REDIRECT_URI);
        let refresh = antigravity_refresh_payload("R1");
        assert_eq!(refresh["grant_type"], "refresh_token");
        assert_eq!(refresh["refresh_token"], "R1");
    }

    #[test]
    fn stored_secret_parses_raw_and_json() {
        let raw = parse_stored_secret("  sk-raw  ");
        assert_eq!(raw.access_token, "sk-raw");
        assert_eq!(raw.refresh_token, None);
        let json = parse_stored_secret(
            r#"{"access_token":"a","refresh_token":"r","expires_in_secs":3600}"#,
        );
        assert_eq!(json.access_token, "a");
        assert_eq!(json.refresh_token.as_deref(), Some("r"));
        // Broken JSON falls back to raw (will fail auth cleanly, never panic).
        let broken = parse_stored_secret("{oops");
        assert_eq!(broken.access_token, "{oops");
    }

    #[test]
    fn token_response_requires_access_token() {
        assert!(parse_token_response(&json!({})).is_err());
        let t = parse_token_response(&json!({"access_token": "a", "expires_in": 3600})).unwrap();
        assert_eq!(t.access_token, "a");
        assert_eq!(t.expires_in_secs, Some(3600));
    }
}
