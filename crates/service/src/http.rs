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

/// The one process-wide HTTP client. `reqwest::Client` clones share the
/// connection pool internally, so handing out clones keeps DNS/TLS
/// connections alive across refresh cycles instead of rebuilding the
/// pool (and re-handshaking) on every fetch/login poll. Built lazily on
/// first use, which is always inside the tokio runtime.
pub(crate) fn shared_http_client() -> reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .user_agent("OmniBar/0.1.0")
                .build()
                .unwrap_or_default()
        })
        .clone()
}

/// Back-compat alias: every caller now shares the process-wide client.
pub(crate) fn auth_http_client() -> reqwest::Client {
    shared_http_client()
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

/// Whether storing a credential for `account_id` would stay within the
/// per-provider account cap. The legacy `default` account always fits (it
/// resolves implicitly), as does an already-registered account; a *new*
/// account fits only while the effective count — registry entries plus
/// the implicit `default` when it holds a credential — is below the cap.
/// Pure decision over the registry snapshot so callers (paste-key flow)
/// can refuse *before* writing a secret that normalization would orphan.
pub fn account_slot_available(state: &AppState, provider: ProviderId, account_id: &str) -> bool {
    if account_id == "default" {
        return true;
    }
    let settings = crate::settings::current_settings(state);
    let vault = provider.vault_id();
    let mut registered: Vec<&str> = settings
        .provider_accounts
        .iter()
        .filter(|a| a.provider == vault)
        .map(|a| a.id.as_str())
        .collect();
    if registered.contains(&account_id) {
        return true;
    }
    let has_default_credential = crate::state::has_stored_credential(state, provider, "default");
    if has_default_credential && !registered.contains(&"default") {
        registered.push("default");
    }
    registered.len() < crate::settings::MAX_ACCOUNTS_PER_PROVIDER
}

/// Persist registry metadata for a freshly stored non-default account.
/// Done service-side (not left to the Settings UI poll loop) so a login
/// that completes after Settings closed cannot orphan its credential:
/// resolution only sees registered accounts plus the implicit `default`.
/// An existing entry keeps its label (the UI may refine it afterwards).
fn register_stored_account(state: &AppState, provider: ProviderId, account_id: &str) {
    if account_id == "default" {
        return;
    }
    let vault = provider.vault_id().to_string();
    let mut accounts = crate::settings::current_settings(state).provider_accounts;
    if accounts
        .iter()
        .any(|a| a.provider == vault && a.id == account_id)
    {
        return;
    }
    accounts.push(crate::settings::AccountMeta {
        provider: vault,
        id: account_id.to_string(),
        label: None,
        widget_hidden: false,
    });
    let _ = crate::settings::settings_update(
        state,
        crate::settings::SettingsPatch {
            provider_accounts: Some(accounts),
            ..Default::default()
        },
    );
}

pub fn store_tokens_for(
    state: &AppState,
    provider: ProviderId,
    account_id: &str,
    tokens: &TokenSet,
) -> Result<(), String> {
    // Refuse a brand-new account beyond the cap *before* writing any
    // secret: registry normalization would silently drop its metadata
    // and orphan the vault entry while the flow reported success.
    if !account_slot_available(state, provider, account_id) {
        return Err("account limit reached for provider".to_string());
    }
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
    write_token_entries(&state.store, provider, account_id, &stamped)?;
    // Register service-side so resolution can see this account even if
    // the Settings UI that started the login is already gone.
    register_stored_account(state, provider, account_id);
    // The stored expiry just changed; cached alert-tick expiries are stale.
    state.invalidate_expiry_cache();
    Ok(())
}

/// Write a stamped token set's vault entries for one account: the main
/// entry plus the optional `{account}:refresh` split entry (stale split
/// entries are cleared when a single-entry set replaces a split one).
/// Generic over the store so tests can prove per-account isolation
/// against an in-memory vault.
fn write_token_entries<S: SecretStore>(
    store: &S,
    provider: ProviderId,
    account_id: &str,
    stamped: &TokenSet,
) -> Result<(), String> {
    let (entry, refresh_entry) = token_storage_parts(stamped);
    store
        .set(provider, account_id, &entry)
        .map_err(|e| e.to_string())?;
    let refresh_key = format!("{account_id}:refresh");
    match &refresh_entry {
        Some(refresh_json) => {
            store
                .set(provider, &refresh_key, refresh_json)
                .map_err(|e| e.to_string())?;
        }
        None => {
            let _ = store.delete(provider, &refresh_key);
        }
    }
    Ok(())
}

/// Serialized TokenSets longer than this are split across two vault
/// entries: the Windows credential manager rejects password blobs around
/// the 2560 UTF-16-unit platform limit (Kimi's token pair alone is ~1.3k
/// chars), so each entry stays well under it.
pub(crate) const SINGLE_ENTRY_MAX_CHARS: usize = 1000;

/// Decide the vault layout for a token set: (default entry, optional
/// refresh entry). Small sets keep the legacy single-JSON layout.
pub(crate) fn token_storage_parts(tokens: &TokenSet) -> (String, Option<String>) {
    let serialized = serde_json::to_string(tokens).unwrap_or_default();
    if serialized.chars().count() <= SINGLE_ENTRY_MAX_CHARS {
        (serialized, None)
    } else {
        let refresh_json = serde_json::json!({
            "refresh_token": tokens.refresh_token,
            "expires_at_unix": tokens.expires_at_unix,
        })
        .to_string();
        (tokens.access_token.clone(), Some(refresh_json))
    }
}

/// Parse a split-layout credential (raw access token in "default",
/// {"refresh_token","expires_at_unix"} JSON in "default:refresh").
/// Returns None when the default entry is a legacy combined JSON instead.
pub(crate) fn parse_split_credential(
    default_entry: &str,
    refresh_entry: &str,
) -> Option<core::auth::StoredCredential> {
    if default_entry.trim_start().starts_with('{') {
        return None;
    }
    let v: Value = serde_json::from_str(refresh_entry).ok()?;
    let refresh = v
        .get("refresh_token")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let expires = v.get("expires_at_unix").and_then(|x| x.as_i64());
    Some(core::auth::StoredCredential {
        access_token: default_entry.to_string(),
        refresh_token: refresh,
        expires_at_unix: expires,
    })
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

#[cfg(test)]
mod tests {
    use super::{parse_split_credential, token_storage_parts};
    use core::auth::TokenSet;

    fn tokens(access_len: usize, refresh_len: usize) -> TokenSet {
        TokenSet {
            access_token: "a".repeat(access_len),
            refresh_token: Some("r".repeat(refresh_len)),
            expires_in_secs: Some(900),
            expires_at_unix: Some(1_700_000_900),
        }
    }

    #[test]
    fn small_tokens_stay_single_entry() {
        let t = tokens(40, 40);
        let (entry, refresh) = token_storage_parts(&t);
        assert!(entry.starts_with('{'));
        assert!(refresh.is_none());
        let cred = core::auth::parse_stored_secret(&entry);
        assert_eq!(cred.access_token, t.access_token);
        assert_eq!(cred.refresh_token, t.refresh_token);
        assert_eq!(cred.expires_at_unix, Some(1_700_000_900));
    }

    #[test]
    fn large_tokens_split_and_round_trip() {
        // Kimi-sized pair (~1.3k chars combined) must split so each vault
        // entry stays well under the Windows credential size limit.
        let t = tokens(614, 617);
        let (entry, refresh) = token_storage_parts(&t);
        assert!(!entry.starts_with('{'));
        assert_eq!(entry.len(), 614);
        let refresh = refresh.expect("split refresh entry");
        assert!(refresh.chars().count() < 1000, "refresh entry {refresh}");
        let cred = parse_split_credential(&entry, &refresh).expect("split parse");
        assert_eq!(cred.access_token, t.access_token);
        assert_eq!(cred.refresh_token, t.refresh_token);
        assert_eq!(cred.expires_at_unix, Some(1_700_000_900));
    }

    #[test]
    fn split_threshold_boundary_and_refresh_none() {
        // Exactly 1000 serialized chars stays single-entry; 1001 splits.
        let mk = |n: usize| TokenSet {
            access_token: "a".repeat(n),
            refresh_token: Some("r".repeat(10)),
            expires_in_secs: Some(900),
            expires_at_unix: Some(1_700_000_900),
        };
        let (mut lo, mut hi) = (0usize, 0usize);
        for n in 0..3000 {
            let c = serde_json::to_string(&mk(n)).unwrap().chars().count();
            if c == 1000 {
                lo = n;
            }
            if c == 1001 {
                hi = n;
            }
        }
        assert!(token_storage_parts(&mk(lo)).1.is_none());
        let (entry, refresh) = token_storage_parts(&mk(hi));
        assert!(refresh.is_some() && !entry.starts_with('{'));
        // Long access token with refresh=None still round-trips as split.
        let t = TokenSet {
            access_token: "a".repeat(1500),
            refresh_token: None,
            expires_in_secs: None,
            expires_at_unix: Some(99),
        };
        let (entry, refresh) = token_storage_parts(&t);
        let cred = parse_split_credential(&entry, &refresh.unwrap()).unwrap();
        assert_eq!(cred.access_token.len(), 1500);
        assert_eq!(cred.refresh_token, None);
        assert_eq!(cred.expires_at_unix, Some(99));
    }

    #[test]
    fn account_slot_and_registration_respect_cap() {
        use core::ProviderId;
        let st = crate::state::AppState::new();
        // Fresh provider: a new account fits, and service-side
        // registration makes it resolvable without any UI poll.
        assert!(super::account_slot_available(
            &st,
            ProviderId::Kimi,
            "acc-1"
        ));
        super::register_stored_account(&st, ProviderId::Kimi, "acc-1");
        let accounts = crate::settings::current_settings(&st).provider_accounts;
        assert!(accounts
            .iter()
            .any(|a| a.provider == "kimi" && a.id == "acc-1" && a.label.is_none()));
        // Legacy default never needs registration and always fits.
        super::register_stored_account(&st, ProviderId::Kimi, "default");
        assert!(super::account_slot_available(
            &st,
            ProviderId::Kimi,
            "default"
        ));
        assert!(!crate::settings::current_settings(&st)
            .provider_accounts
            .iter()
            .any(|a| a.id == "default"));
        // At the cap a *new* account is refused, existing ones still fit.
        let mut full: Vec<crate::settings::AccountMeta> = vec![crate::settings::AccountMeta {
            provider: "kimi".to_string(),
            id: "acc-1".to_string(),
            label: Some("mine".to_string()),
            widget_hidden: false,
        }];
        full.extend((2..=10).map(|i| crate::settings::AccountMeta {
            provider: "kimi".to_string(),
            id: format!("acc-{i:02}"),
            label: None,
            widget_hidden: false,
        }));
        crate::settings::settings_update(
            &st,
            crate::settings::SettingsPatch {
                provider_accounts: Some(full),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!super::account_slot_available(
            &st,
            ProviderId::Kimi,
            "acc-new"
        ));
        assert!(super::account_slot_available(
            &st,
            ProviderId::Kimi,
            "acc-1"
        ));
        // Re-registering an existing account preserves its label.
        super::register_stored_account(&st, ProviderId::Kimi, "acc-1");
        let accounts = crate::settings::current_settings(&st).provider_accounts;
        assert_eq!(
            accounts
                .iter()
                .find(|a| a.id == "acc-1")
                .and_then(|a| a.label.as_deref()),
            Some("mine")
        );
    }

    #[test]
    fn split_writes_are_isolated_per_account() {
        use core::{MemorySecretStore, ProviderId, SecretStore};
        let store = MemorySecretStore::default();
        // Both accounts hold split token sets.
        let t1 = tokens(614, 617);
        let t2 = tokens(700, 650);
        super::write_token_entries(&store, ProviderId::Kimi, "acc-1", &t1).unwrap();
        super::write_token_entries(&store, ProviderId::Kimi, "acc-2", &t2).unwrap();
        let (e1, r1) = token_storage_parts(&t1);
        let (e2, r2) = token_storage_parts(&t2);
        assert_eq!(
            store.get(ProviderId::Kimi, "acc-1").unwrap().as_deref(),
            Some(e1.as_str())
        );
        assert_eq!(
            store
                .get(ProviderId::Kimi, "acc-1:refresh")
                .unwrap()
                .as_deref(),
            r1.as_deref()
        );
        assert_eq!(
            store.get(ProviderId::Kimi, "acc-2").unwrap().as_deref(),
            Some(e2.as_str())
        );
        let acc2_refresh_before = store.get(ProviderId::Kimi, "acc-2:refresh").unwrap();
        // Overwriting acc-1 with a small single-entry set clears only
        // acc-1's stale refresh entry; acc-2 stays byte-identical.
        super::write_token_entries(&store, ProviderId::Kimi, "acc-1", &tokens(40, 40)).unwrap();
        assert_eq!(store.get(ProviderId::Kimi, "acc-1:refresh").unwrap(), None);
        assert_eq!(
            store.get(ProviderId::Kimi, "acc-2").unwrap().as_deref(),
            Some(e2.as_str())
        );
        assert_eq!(
            store.get(ProviderId::Kimi, "acc-2:refresh").unwrap(),
            acc2_refresh_before
        );
    }

    #[test]
    fn split_parse_rejects_legacy_combined_entry() {
        let combined = r#"{"access_token":"a","refresh_token":"r"}"#;
        assert!(parse_split_credential(combined, "{}").is_none());
    }
}
