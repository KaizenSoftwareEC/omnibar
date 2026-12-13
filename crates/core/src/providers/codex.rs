use super::{base, get_f64, get_str, label_for_window_seconds, parse_instant, window, ParseError};
use crate::{Balance, ProviderId, ProviderSnapshot};
use serde_json::Value;

// ---------------------------------------------------------------------------
// Codex — GET https://chatgpt.com/backend-api/wham/usage (Bearer OAuth/PAT)
// ---------------------------------------------------------------------------

pub fn parse_codex_usage(v: &Value, now: i64) -> Result<ProviderSnapshot, ParseError> {
    let mut snap = base(ProviderId::Codex, now);
    snap.plan = get_str(v, &["plan_type", "planType"]).map(str::to_string);
    let rl = v
        .get("rate_limit")
        .or_else(|| v.get("rate_limits"))
        .ok_or_else(|| ParseError("codex usage: missing rate_limit".into()))?;

    let push_window = |snap: &mut ProviderSnapshot, key: &str, fallback_label: &str| {
        if let Some(w) = rl.get(key) {
            if let Some(used) = get_f64(w, &["used_percent", "usage_percent", "percent"]) {
                let secs = get_f64(w, &["limit_window_seconds"]).map(|s| s as u64);
                let label = secs
                    .map(label_for_window_seconds)
                    .unwrap_or_else(|| fallback_label.to_string());
                let reset = w.get("reset_at").and_then(parse_instant);
                let id = format!("{key}-{}", secs.unwrap_or(0));
                snap.windows.push(window(&id, &label, used, reset, secs));
            }
        }
    };
    push_window(&mut snap, "primary_window", "primary");
    push_window(&mut snap, "secondary_window", "secondary");
    push_window(&mut snap, "code_review_window", "code review");

    // rate_limits[] array form (tertiary/monthly in some responses).
    if let Some(arr) = rl.as_array() {
        for (i, w) in arr.iter().enumerate() {
            if let Some(used) = get_f64(w, &["used_percent", "usage_percent", "percent"]) {
                let secs = get_f64(w, &["limit_window_seconds"]).map(|s| s as u64);
                let label = secs
                    .map(label_for_window_seconds)
                    .unwrap_or_else(|| format!("window {}", i + 1));
                let reset = w.get("reset_at").and_then(parse_instant);
                snap.windows
                    .push(window(&format!("arr-{i}"), &label, used, reset, secs));
            }
        }
    }
    if snap.windows.is_empty() {
        return Err(ParseError("codex usage: no quota windows".into()));
    }

    if let Some(credits) = rl.get("credits").or_else(|| v.get("credits")) {
        let has = credits
            .get("has_credits")
            .and_then(|x| x.as_bool())
            .unwrap_or(false);
        let unlimited = credits
            .get("unlimited")
            .and_then(|x| x.as_bool())
            .unwrap_or(false);
        if has && !unlimited {
            if let Some(amount) = get_f64(credits, &["balance"]) {
                snap.balances.push(Balance {
                    label: "balance.credits".into(),
                    amount,
                    currency: "USD".into(),
                });
            }
        }
    }
    if let Some(n) = v
        .get("rate_limit_reset_credits")
        .and_then(|c| get_f64(c, &["available_count"]))
    {
        if n > 0.0 {
            snap.detail = Some("detail.resetCreditsAvailable".into());
            snap.detail_value = Some(n as i64);
        }
    }
    Ok(snap)
}
