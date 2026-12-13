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
