use super::set_pending_status;
use crate::http::{
    auth_http_client, form_pairs, kimi_auth_base, open_url, post_form, random_from,
    store_tokens_for,
};
use crate::pipeline::compute_snapshots_fresh;
use crate::settings::current_settings;
use crate::state::{AppState, PendingAuth};
use core::auth::{
    kimi_device_authorization_payload, kimi_device_token_payload, parse_token_response,
};
use core::ProviderId;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

pub(super) fn is_trusted_kimi_uri(uri: &str) -> bool {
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
