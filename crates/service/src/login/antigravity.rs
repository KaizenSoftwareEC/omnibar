use super::{begin_loopback_login, PKCE_ALPHABET};
use crate::http::{antigravity_client_credentials, random_from};
use crate::state::{AppState, PendingAuth};
use core::auth::{antigravity_authorize_url, pkce_challenge, ANTIGRAVITY_CLIENT_ID};
use core::ProviderId;
use std::sync::Arc;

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
