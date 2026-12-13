use super::{begin_loopback_login, PKCE_ALPHABET};
use crate::http::random_from;
use crate::state::{AppState, PendingAuth};
use core::auth::{codex_authorize_url, pkce_challenge};
use core::ProviderId;
use std::sync::Arc;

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
