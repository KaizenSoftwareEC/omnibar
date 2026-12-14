//! Snapshot pipeline: fetch each configured provider, refresh on
//! auth rejection, fall back to last-known-good, sample history.

use crate::http::{refresh_provider, retry_after_secs, store_tokens_for};
use crate::state::{record_samples, AppState};
use core::providers::{
    parse_antigravity_quota, parse_claude_usage, parse_codex_usage, parse_kimi_usage,
};
use core::{ProviderId, ProviderSnapshot, SnapshotStatus};
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub(crate) fn empty_snapshot(
    provider: ProviderId,
    account_id: &str,
    account_label: Option<String>,
    status: SnapshotStatus,
    detail: &str,
) -> ProviderSnapshot {
    ProviderSnapshot {
        provider,
        account_id: account_id.to_string(),
        account_label,
        auth_method: None,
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

/// Returns an i18n key (the UI translates it via the locale dictionaries).
pub(crate) fn login_hint(provider: ProviderId) -> &'static str {
    match provider {
        ProviderId::Claude => "detail.loginClaude",
        ProviderId::Codex => "detail.loginCodex",
        ProviderId::Kimi => "detail.loginKimi",
        ProviderId::Antigravity => "detail.loginAntigravity",
        ProviderId::OpenCode => "detail.loginOpenCode",
    }
}

/// Local accounts never rotate OAuth refresh tokens in place (SECURITY.md):
/// rotating a refresh token shared with OpenCode could invalidate the user's
/// OpenCode session. Expired local imports are renewed by explicit re-import.
pub(crate) fn allows_in_place_refresh(provider: ProviderId) -> bool {
    provider.kind() == core::ProviderKind::Remote
}

/// Resolve a `Local` provider account to the remote provider whose quota API
/// it queries, plus its Kimi region override (`.ai` vs `.com`).
fn upstream_fetch_target(
    state: &AppState,
    provider: ProviderId,
    account_id: &str,
    kimi_international: bool,
) -> (ProviderId, bool) {
    if provider != ProviderId::OpenCode {
        return (provider, kimi_international);
    }
    let settings = crate::settings::current_settings(state);
    let key = crate::settings::local_account_key(provider, account_id);
    let Some(source) = settings.local_accounts.get(&key) else {
        return (provider, kimi_international);
    };
    let upstream = ProviderId::all_ordered()
        .into_iter()
        .find(|p| p.kind() == core::ProviderKind::Remote && p.vault_id() == source.upstream)
        .unwrap_or(provider);
    let kimi_intl = core::connectors::opencode::kimi_international_for(&source.integration_id)
        .unwrap_or(kimi_international);
    (upstream, kimi_intl)
}

#[derive(Debug)]
pub(crate) enum FetchError {
    AuthExpired,
    RateLimited(Option<u64>),
    /// (i18n key, optional interpolation value) — never token/response body.
    Unavailable(&'static str, Option<i64>),
}

/// How long an Antigravity plan label stays cached. Plans change on
/// upgrades/downgrades only; an hour of label staleness is invisible.
pub const PLAN_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(3600);

pub(crate) async fn fetch_live(
    state: &AppState,
    account_id: &str,
    client: &reqwest::Client,
    provider: ProviderId,
    token: &str,
    kimi_international: bool,
) -> Result<ProviderSnapshot, FetchError> {
    let requested = provider;
    let (provider, kimi_international) =
        upstream_fetch_target(state, provider, account_id, kimi_international);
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
                .get(format!(
                    "{}/coding/v1/usages",
                    crate::http::kimi_api_base(kimi_international)
                ))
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
        // `upstream_fetch_target` maps OpenCode accounts to their remote
        // provider above; an unmapped local account fails closed.
        ProviderId::OpenCode => {
            return Err(FetchError::Unavailable("detail.invalidResponse", None));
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
        ProviderId::OpenCode => {
            return Err(FetchError::Unavailable("detail.invalidResponse", None));
        }
    };
    let mut snap = parsed.map_err(|_| FetchError::Unavailable("detail.invalidResponse", None))?;
    if provider == ProviderId::Antigravity {
        // Best-effort plan label from loadCodeAssist (quota already
        // parsed), cached per account: it is a second request on every
        // refresh for a value that only changes on plan upgrades.
        let cached = state
            .plan_cache
            .lock()
            .ok()
            .and_then(|c| c.get(account_id).cloned())
            .filter(|(at, _)| at.elapsed() < PLAN_CACHE_TTL)
            .map(|(_, plan)| plan);
        match cached {
            Some(plan) => snap.plan = Some(plan),
            None => {
                if let Ok(plan) = fetch_antigravity_plan(client, token).await {
                    if !plan.is_empty() {
                        if let Ok(mut c) = state.plan_cache.lock() {
                            c.insert(
                                account_id.to_string(),
                                (std::time::Instant::now(), plan.clone()),
                            );
                        }
                        snap.plan = Some(plan);
                    }
                }
            }
        }
    }
    snap.provider = requested;
    Ok(snap)
}

/// Google AI plan/tier label via loadCodeAssist (best-effort, never fatal).
pub(crate) async fn fetch_antigravity_plan(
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

pub(crate) fn snapshot_from_error(
    state: &AppState,
    provider: ProviderId,
    account_id: &str,
    account_label: Option<String>,
    err: FetchError,
) -> ProviderSnapshot {
    match err {
        FetchError::AuthExpired => empty_snapshot(
            provider,
            account_id,
            account_label.clone(),
            SnapshotStatus::AuthExpired,
            "detail.sessionExpired",
        ),
        FetchError::RateLimited(secs) => {
            let mut snap = state
                .cache
                .lock()
                .ok()
                .and_then(|c| c.get(&(provider, account_id.to_string())).cloned())
                .unwrap_or_else(|| {
                    empty_snapshot(
                        provider,
                        account_id,
                        account_label.clone(),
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
                .and_then(|c| c.get(&(provider, account_id.to_string())).cloned())
                .unwrap_or_else(|| {
                    empty_snapshot(
                        provider,
                        account_id,
                        account_label.clone(),
                        SnapshotStatus::Unavailable,
                        key,
                    )
                });
            snap.stale = true;
            snap.detail = Some(key.to_string());
            snap.detail_value = value;
            snap
        }
    }
}

pub(crate) fn accept_snapshot(state: &AppState, snap: ProviderSnapshot) -> ProviderSnapshot {
    if let Ok(mut cache) = state.cache.lock() {
        cache.insert((snap.provider, snap.account_id.clone()), snap.clone());
    }
    record_samples(state, &snap);
    snap
}

/// One provider's snapshot: live fetch, one refresh-token retry on 401/403,
/// then last-known-good stale data on transient failures.
pub(crate) async fn resolve_snapshot(
    state: &AppState,
    client: &reqwest::Client,
    provider: ProviderId,
    account_id: &str,
    account_label: Option<String>,
    stored: &core::auth::StoredCredential,
) -> ProviderSnapshot {
    let kimi_international = crate::settings::current_settings(state).kimi_international;
    let stamp = |mut snap: ProviderSnapshot| -> ProviderSnapshot {
        snap.account_id = account_id.to_string();
        snap.account_label = account_label.clone();
        // Local imports intentionally drop the shared refresh token, so the
        // recorded source method is the truthful badge ("oauth" vs "key").
        let recorded_method = if provider.kind() == core::ProviderKind::Local {
            let settings = crate::settings::current_settings(state);
            settings
                .local_accounts
                .get(&crate::settings::local_account_key(provider, account_id))
                .map(|s| s.auth_method.clone())
                .filter(|m| matches!(m.as_str(), "oauth" | "key"))
        } else {
            None
        };
        let inferred = if stored
            .refresh_token
            .as_deref()
            .is_some_and(|r| !r.is_empty())
        {
            "oauth"
        } else {
            "key"
        };
        snap.auth_method = Some(recorded_method.unwrap_or_else(|| inferred.to_string()));
        snap
    };
    match fetch_live(
        state,
        account_id,
        client,
        provider,
        &stored.access_token,
        kimi_international,
    )
    .await
    {
        Ok(snap) => accept_snapshot(state, stamp(snap)),
        Err(FetchError::AuthExpired) => {
            if allows_in_place_refresh(provider) {
                if let Some(refresh) = stored.refresh_token.clone() {
                    if let Ok(tokens) = refresh_provider(
                        provider,
                        &refresh,
                        crate::http::kimi_auth_base(kimi_international),
                    )
                    .await
                    {
                        let _ = store_tokens_for(state, provider, account_id, &tokens);
                        return match fetch_live(
                            state,
                            account_id,
                            client,
                            provider,
                            &tokens.access_token,
                            kimi_international,
                        )
                        .await
                        {
                            Ok(snap) => accept_snapshot(state, stamp(snap)),
                            Err(e) => {
                                snapshot_from_error(state, provider, account_id, account_label, e)
                            }
                        };
                    }
                }
            }
            snapshot_from_error(
                state,
                provider,
                account_id,
                account_label,
                FetchError::AuthExpired,
            )
        }
        Err(e) => snapshot_from_error(state, provider, account_id, account_label, e),
    }
}

/// How long a just-completed fetch is reused for coalescing duplicate
/// callers (panel open + refresh-on-open + widget spawn commonly fire
/// together). Longer than this, a call always fetches fresh.
pub const FETCH_COALESCE_WINDOW: std::time::Duration = std::time::Duration::from_secs(2);

/// Fetch snapshots single-flight: concurrent callers serialize on the
/// state fetch lock, and a caller arriving within
/// [`FETCH_COALESCE_WINDOW`] of the last completed fetch reuses its
/// result instead of re-reading the vault and re-hitting every provider.
/// Login completions use [`compute_snapshots_fresh`] to bypass the window.
pub async fn compute_snapshots(state: &AppState) -> Vec<ProviderSnapshot> {
    compute_snapshots_coalesced(state, false).await
}

/// Like [`compute_snapshots`] but always runs a fresh network pass (used
/// right after a login stores new credentials, where a coalesced result
/// from before the login would be stale).
pub async fn compute_snapshots_fresh(state: &AppState) -> Vec<ProviderSnapshot> {
    compute_snapshots_coalesced(state, true).await
}

async fn compute_snapshots_coalesced(state: &AppState, force: bool) -> Vec<ProviderSnapshot> {
    let _guard = state.fetch_lock.lock().await;
    if !force {
        if let Ok(slot) = state.fetch_cache.lock() {
            if let Some((at, snaps)) = slot.as_ref() {
                if at.elapsed() < FETCH_COALESCE_WINDOW {
                    return (**snaps).clone();
                }
            }
        }
    }
    let snaps = compute_snapshots_inner(state).await;
    let shared = std::sync::Arc::new(snaps);
    if let Ok(mut slot) = state.fetch_cache.lock() {
        *slot = Some((std::time::Instant::now(), shared.clone()));
    }
    (*shared).clone()
}

async fn compute_snapshots_inner(state: &AppState) -> Vec<ProviderSnapshot> {
    let client = crate::http::shared_http_client();
    let settings = crate::settings::current_settings(state);

    // Collect every resolvable account first, then fetch them
    // concurrently: with up to 10 accounts per provider, one slow or
    // hanging account must not delay every later account in the cycle.
    // `join_all` preserves job order (global registry order), so the
    // emitted snapshots follow the user's account order across
    // providers. Shared state touched by concurrent resolves (snapshot
    // cache, history, settings) is mutex-guarded.
    struct Job {
        provider: ProviderId,
        account_id: String,
        account_label: Option<String>,
        stored: core::auth::StoredCredential,
    }
    let global = settings
        .resolved_accounts_global(&|p| crate::state::has_stored_credential(state, p, "default"));
    let mut slots: Vec<Option<ProviderSnapshot>> = Vec::with_capacity(global.len());
    let mut jobs: Vec<Job> = Vec::new();
    let mut covered: std::collections::HashSet<ProviderId> = Default::default();
    for (provider, account_id, account_label) in &global {
        covered.insert(*provider);
        match crate::state::load_stored_credential(state, *provider, account_id) {
            Some(stored) => {
                slots.push(None);
                jobs.push(Job {
                    provider: *provider,
                    account_id: account_id.clone(),
                    account_label: account_label.clone(),
                    stored,
                });
            }
            None => slots.push(Some(empty_snapshot(
                *provider,
                account_id,
                account_label.clone(),
                SnapshotStatus::AuthRequired,
                login_hint(*provider),
            ))),
        }
    }
    let resolved = futures::future::join_all(jobs.iter().map(|job| {
        resolve_snapshot(
            state,
            &client,
            job.provider,
            &job.account_id,
            job.account_label.clone(),
            &job.stored,
        )
    }))
    .await;
    let mut resolved_iter = resolved.into_iter();
    let mut out: Vec<ProviderSnapshot> = slots
        .into_iter()
        .map(|slot| {
            slot.or_else(|| resolved_iter.next())
                .expect("job result slot")
        })
        .collect();
    for provider in ProviderId::all_ordered() {
        if !covered.contains(&provider) {
            out.push(empty_snapshot(
                provider,
                "default",
                None,
                SnapshotStatus::AuthRequired,
                login_hint(provider),
            ));
        }
    }
    out
}

pub(crate) fn parse_provider(s: &str) -> Result<ProviderId, String> {
    match s.to_ascii_lowercase().as_str() {
        "antigravity" => Ok(ProviderId::Antigravity),
        "claude" => Ok(ProviderId::Claude),
        "codex" => Ok(ProviderId::Codex),
        "kimi" => Ok(ProviderId::Kimi),
        "opencode" => Ok(ProviderId::OpenCode),
        other => Err(format!("unknown provider: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opencode_parses_and_never_refreshes_in_place() {
        assert_eq!(parse_provider("opencode"), Ok(ProviderId::OpenCode));
        assert_eq!(parse_provider("OpenCode"), Ok(ProviderId::OpenCode));
        assert!(!allows_in_place_refresh(ProviderId::OpenCode));
        for p in [
            ProviderId::Antigravity,
            ProviderId::Claude,
            ProviderId::Codex,
            ProviderId::Kimi,
        ] {
            assert!(allows_in_place_refresh(p));
        }
        assert_eq!(login_hint(ProviderId::OpenCode), "detail.loginOpenCode");
    }

    #[test]
    fn opencode_upstream_routing_region_and_vault_roundtrip() {
        use crate::settings::{local_account_key, AccountMeta, AppSettings, LocalAccountSource};
        let mk = |acc: &str, integ: &str, upstream: &str, intl: bool| {
            let st = crate::state::AppState::new();
            let mut s = AppSettings::default();
            s.kimi_international = intl;
            s.provider_accounts.push(AccountMeta {
                provider: "opencode".into(),
                id: acc.into(),
                label: None,
                widget_hidden: false,
            });
            s.local_accounts.insert(
                local_account_key(ProviderId::OpenCode, acc),
                LocalAccountSource {
                    connector: "opencode".into(),
                    environment: "wsl:Ubuntu".into(),
                    integration_id: integ.into(),
                    connection_id: "c1".into(),
                    upstream: upstream.into(),
                    auth_method: "oauth".into(),
                },
            );
            *st.settings.lock().unwrap() = s.normalized();
            st
        };
        let st = mk("acc-g", "kimi-code-plan-global", "kimi", false);
        assert_eq!(
            upstream_fetch_target(&st, ProviderId::OpenCode, "acc-g", false),
            (ProviderId::Kimi, true)
        );
        let st = mk("acc-c", "kimi-code-plan", "kimi", true);
        assert_eq!(
            upstream_fetch_target(&st, ProviderId::OpenCode, "acc-c", true),
            (ProviderId::Kimi, false)
        );
        let st = mk("acc-gen", "kimi", "kimi", true);
        assert_eq!(
            upstream_fetch_target(&st, ProviderId::OpenCode, "acc-gen", true),
            (ProviderId::Kimi, true)
        );
        assert_eq!(
            upstream_fetch_target(&st, ProviderId::OpenCode, "acc-gen", false),
            (ProviderId::Kimi, false)
        );
        let st = mk("acc-cl", "anthropic", "claude", false);
        assert_eq!(
            upstream_fetch_target(&st, ProviderId::OpenCode, "acc-cl", true),
            (ProviderId::Claude, true)
        );
        let st = crate::state::AppState::new();
        assert_eq!(
            upstream_fetch_target(&st, ProviderId::OpenCode, "missing", false),
            (ProviderId::OpenCode, false)
        );
        assert_eq!(
            upstream_fetch_target(&st, ProviderId::Kimi, "default", true),
            (ProviderId::Kimi, true)
        );

        let secret = core::connectors::opencode::OpenCodeSecret::OAuth {
            access: "at-xyz".into(),
            expires_ms: Some(1_761_735_358_000),
        };
        let ts = secret.into_token_set();
        let (entry, refresh_entry) = crate::http::token_storage_parts(&ts);
        assert!(refresh_entry.is_none());
        let parsed = core::auth::parse_stored_secret(&entry);
        assert_eq!(parsed.refresh_token, None);
        assert_eq!(parsed.expires_at_unix, Some(1_761_735_358));
        assert!(!allows_in_place_refresh(ProviderId::OpenCode));
    }
}
