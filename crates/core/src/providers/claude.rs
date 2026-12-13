use super::{base, get_f64, get_str, parse_instant, window, ParseError};
use crate::{Balance, ProviderId, ProviderSnapshot};
use serde_json::Value;

// ---------------------------------------------------------------------------
// Claude — GET https://api.anthropic.com/api/oauth/usage (Bearer OAuth)
// ---------------------------------------------------------------------------

pub fn parse_claude_usage(
    v: &Value,
    plan_hint: Option<&str>,
    now: i64,
) -> Result<ProviderSnapshot, ParseError> {
    let mut snap = base(ProviderId::Claude, now);
    snap.plan = plan_hint.map(str::to_string);

    if let Some(limits) = v
        .get("limits")
        .and_then(|x| x.as_array())
        .filter(|a| !a.is_empty())
    {
        for lim in limits {
            let Some(percent) = get_f64(lim, &["percent", "utilization"]) else {
                continue;
            };
            let kind = get_str(lim, &["kind"]).unwrap_or("window");
            let model = lim
                .get("scope")
                .and_then(|s| s.get("model"))
                .and_then(|m| get_str(m, &["displayName", "id"]));
            let (id, label) = match (kind, model) {
                ("session", _) => ("session".to_string(), "window.5h".to_string()),
                ("weekly_all", _) => ("weekly_all".to_string(), "window.7d".to_string()),
                ("weekly_scoped", Some(m)) => (format!("weekly_{m}"), format!("window.7d · {m}")),
                (k, _) => (k.to_string(), k.replace('_', " ")),
            };
            let reset = lim
                .get("resetsAt")
                .or_else(|| lim.get("resets_at"))
                .and_then(parse_instant);
            snap.windows.push(window(&id, &label, percent, reset, None));
        }
    }
    if snap.windows.is_empty() {
        // Legacy shape: five_hour / seven_day {utilization, resets_at} (percent units).
        for (keys, id, label) in [
            (&["five_hour", "fiveHour"][..], "5h", "window.5h"),
            (&["seven_day", "sevenDay"][..], "7d", "window.7d"),
            (
                &["seven_day_sonnet", "sevenDaySonnet"][..],
                "7d-sonnet",
                "7 day · Sonnet",
            ),
            (
                &["seven_day_opus", "sevenDayOpus"][..],
                "7d-opus",
                "7 day · Opus",
            ),
        ] {
            if let Some(w) = keys.iter().find_map(|k| v.get(k)) {
                if let Some(percent) = get_f64(w, &["utilization", "percent"]) {
                    let reset = w
                        .get("resets_at")
                        .or_else(|| w.get("resetsAt"))
                        .and_then(parse_instant);
                    snap.windows.push(window(id, label, percent, reset, None));
                }
            }
        }
    }
    if snap.windows.is_empty() {
        return Err(ParseError("claude usage: no quota windows".into()));
    }

    // extra_usage credits are in CENTS (verified in Win-CodexBar web_api.rs).
    if let Some(extra) = v.get("extra_usage").or_else(|| v.get("extraUsage")) {
        let enabled = extra
            .get("is_enabled")
            .or_else(|| extra.get("isEnabled"))
            .and_then(|x| x.as_bool())
            .unwrap_or(false);
        if enabled {
            let used_cents = get_f64(extra, &["used_credits", "usedCredits"]).unwrap_or(0.0);
            let limit_cents = get_f64(extra, &["monthly_limit", "monthlyLimit"]);
            let amount = limit_cents
                .map(|lim| ((lim - used_cents) / 100.0).max(0.0))
                .unwrap_or(0.0);
            snap.balances.push(Balance {
                label: "balance.extraUsageLeft".into(),
                amount,
                currency: get_str(extra, &["currency"]).unwrap_or("USD").to_string(),
            });
        }
    }
    Ok(snap)
}
