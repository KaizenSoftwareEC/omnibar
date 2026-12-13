//! Provider response parsers: pure `Value -> ProviderSnapshot`, no network.
//!
//! Endpoint/field shapes are modeled on the reference implementations
//! (Win-CodexBar, KimiCodeBar-Windows, ai-usage-dashboard — all MIT).
//! These are undocumented provider APIs and can change; parsers fail closed
//! with [`ParseError`] instead of guessing, and the app then shows the
//! last-known-good snapshot marked stale.

use crate::{Balance, ProviderId, ProviderSnapshot, QuotaWindow, SnapshotStatus};
use serde_json::Value;

#[derive(Debug)]
pub struct ParseError(pub String);
impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "parse error: {}", self.0)
    }
}
impl std::error::Error for ParseError {}

fn as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn get_f64(obj: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|k| obj.get(k).and_then(as_f64))
}

fn get_str<'a>(obj: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| obj.get(k).and_then(|v| v.as_str()))
}

/// Epoch seconds from a number (sec or ms), numeric string, or RFC3339 string.
fn parse_instant(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .and_then(norm_epoch),
        Value::String(s) => {
            if let Ok(n) = s.trim().parse::<i64>() {
                norm_epoch(n)
            } else {
                rfc3339_to_unix(s.trim())
            }
        }
        _ => None,
    }
}

fn norm_epoch(n: i64) -> Option<i64> {
    // > ~2286 in seconds as ms threshold: treat 13-digit values as millis.
    if n > 10_000_000_000 {
        Some(n / 1000)
    } else if n > 0 {
        Some(n)
    } else {
        None
    }
}

/// Minimal RFC3339 -> unix parser ("2023-11-14T22:13:20Z", offsets supported).
/// Fractional seconds are ignored (resets are minute-granularity displays).
pub fn rfc3339_to_unix(s: &str) -> Option<i64> {
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-');
    let year: i64 = d.next()?.parse().ok()?;
    let month: u32 = d.next()?.parse().ok()?;
    let day: u32 = d.next()?.parse().ok()?;
    let (hms, offset_secs): (&str, i64) = if let Some(t) = time.strip_suffix('Z') {
        (t, 0)
    } else if let Some(pos) = time.rfind(['+', '-']) {
        let (t, off) = time.split_at(pos);
        let sign = if off.starts_with('-') { -1 } else { 1 };
        let mut p = off[1..].split(':');
        let oh: i64 = p.next()?.parse().ok()?;
        let om: i64 = p.next().unwrap_or("0").parse().ok()?;
        (t, sign * (oh * 3600 + om * 60))
    } else {
        (time, 0)
    };
    let mut t = hms.split(':');
    let h: i64 = t.next()?.parse().ok()?;
    let m: i64 = t.next()?.parse().ok()?;
    let sec: i64 = t.next().unwrap_or("0").split('.').next()?.parse().ok()?;
    let days = days_from_civil(year, month, day);
    Some(days * 86400 + h * 3600 + m * 60 + sec - offset_secs)
}

/// Howard Hinnant's days_from_civil.
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = y_adj - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn window(id: &str, label: &str, used: f64, reset: Option<i64>, secs: Option<u64>) -> QuotaWindow {
    QuotaWindow {
        id: id.to_string(),
        label: label.to_string(),
        used_percent: used.clamp(0.0, 100.0),
        resets_at_unix: reset,
        window_seconds: secs,
    }
}

fn base(provider: ProviderId, now: i64) -> ProviderSnapshot {
    ProviderSnapshot {
        provider,
        account_id: "default".to_string(),
        account_label: None,
        auth_method: None,
        plan: None,
        windows: Vec::new(),
        balances: Vec::new(),
        status: SnapshotStatus::Ok,
        fetched_at_unix: now,
        stale: false,
        detail: None,
        detail_value: None,
    }
}

fn label_for_window_seconds(secs: u64) -> String {
    // Canonical durations use i18n keys; the UI translates `window.*`.
    match secs {
        18000 => "window.5h".into(),
        604800 => "window.7d".into(),
        3600 => "window.1h".into(),
        86400 => "window.1d".into(),
        s if s % 86400 == 0 => format!("{} day", s / 86400),
        s if s % 3600 == 0 => format!("{} hour", s / 3600),
        s => format!("{}s", s),
    }
}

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

// ---------------------------------------------------------------------------
// Kimi — GET https://api.kimi.com/coding/v1/usages (Bearer sk-kimi- key / OAuth)
// ---------------------------------------------------------------------------

pub fn parse_kimi_usage(v: &Value, now: i64) -> Result<ProviderSnapshot, ParseError> {
    let mut snap = base(ProviderId::Kimi, now);

    if let Some(level) = v
        .get("user")
        .and_then(|u| u.get("membership"))
        .and_then(|m| get_str(m, &["level"]))
    {
        snap.plan = Some(level.to_string());
    }

    let add_usage = |snap: &mut ProviderSnapshot, u: &Value, id: &str, label: &str| {
        let (Some(limit), Some(used)) = (get_f64(u, &["limit"]), get_f64(u, &["used"])) else {
            return;
        };
        if limit <= 0.0 {
            return;
        }
        let reset = u
            .get("resetTime")
            .or_else(|| u.get("reset_time"))
            .and_then(parse_instant);
        snap.windows
            .push(window(id, label, used / limit * 100.0, reset, None));
    };

    if let Some(limits) = v.get("limits").and_then(|x| x.as_array()) {
        for (i, lim) in limits.iter().enumerate() {
            let label = lim
                .get("window")
                .and_then(|w| {
                    let dur = get_f64(w, &["duration"])?;
                    let unit = get_str(w, &["timeUnit"]).unwrap_or("");
                    Some(match unit {
                        "HOUR" => format!("{} hour", dur as u64),
                        "DAY" => format!("{} day", dur as u64),
                        _ if dur == 300.0 => "window.5h".to_string(),
                        _ => format!("{} min", dur as u64),
                    })
                })
                .unwrap_or_else(|| format!("window {}", i + 1));
            if let Some(detail) = lim.get("detail") {
                add_usage(&mut snap, detail, &format!("limit-{i}"), &label);
            }
        }
    }
    if let Some(usage) = v.get("usage") {
        add_usage(&mut snap, usage, "usage", "window.5h");
    }
    if let Some(total) = v.get("totalQuota").or_else(|| v.get("total_quota")) {
        add_usage(&mut snap, total, "total", "window.total");
    }
    if snap.windows.is_empty() {
        return Err(ParseError("kimi usages: no quota windows".into()));
    }

    // Booster wallet: amountLeft is in 1e-8 CNY units (KimiCodeBar-Windows models.rs).
    if let Some(wallet) = v.get("booster_wallet").or_else(|| v.get("boosterWallet")) {
        let status = get_str(wallet, &["status"]).unwrap_or("");
        if status.eq_ignore_ascii_case("ACTIVE") || status.is_empty() {
            if let Some(balance) = wallet.get("balance") {
                if let Some(left) = get_f64(balance, &["amountLeft", "amount_left"]) {
                    snap.balances.push(Balance {
                        label: "balance.boosterWallet".into(),
                        amount: left / 1e8,
                        currency: "CNY".into(),
                    });
                }
            }
        }
    }
    Ok(snap)
}

// ---------------------------------------------------------------------------
// Antigravity — POST https://daily-cloudcode-pa.googleapis.com/v1internal:retrieveUserQuotaSummary
// NOTE: the unprefixed cloudcode-pa host returns dummy fractions; daily- is required.
// ---------------------------------------------------------------------------

pub fn parse_antigravity_quota(
    v: &Value,
    plan_hint: Option<&str>,
    now: i64,
) -> Result<ProviderSnapshot, ParseError> {
    let mut snap = base(ProviderId::Antigravity, now);
    snap.plan = plan_hint.map(str::to_string);
    let groups = v
        .get("groups")
        .and_then(|g| g.as_array())
        .ok_or_else(|| ParseError("antigravity quota: missing groups".into()))?;

    for group in groups {
        let group_name = get_str(group, &["displayName", "id", "name"]).unwrap_or("");
        let Some(buckets) = group.get("buckets").and_then(|b| b.as_array()) else {
            continue;
        };
        for bucket in buckets {
            if bucket
                .get("disabled")
                .and_then(|x| x.as_bool())
                .unwrap_or(false)
            {
                continue;
            }
            // remainingFraction direct, or remaining{case,value} oneof shape.
            let remaining = get_f64(bucket, &["remainingFraction", "remaining_fraction"])
                .or_else(|| bucket.get("remaining").and_then(|r| get_f64(r, &["value"])));
            let Some(remaining) = remaining else { continue };
            let bucket_id = get_str(bucket, &["bucketId", "id"]).unwrap_or("bucket");
            // Model-group labels: the API reuses one displayName ("Weekly
            // Limit Remaining") for both the Gemini and the Claude/GPT
            // weekly buckets, so derive a localized key from group + kind
            // instead of surfacing the raw English bucket name.
            let bucket_lower = bucket_id.to_ascii_lowercase();
            let group_lower = group_name.to_ascii_lowercase();
            let kind = if bucket_lower.contains("week") || bucket_lower.contains("7d") {
                Some("Weekly")
            } else if bucket_lower.contains("session") || bucket_lower.contains("5h") {
                Some("FiveHour")
            } else {
                None
            };
            let label = match (
                group_lower.contains("gemini"),
                group_lower.contains("claude") || group_lower.contains("gpt"),
                kind,
            ) {
                (true, _, Some("Weekly")) => "window.geminiWeekly".to_string(),
                (true, _, Some("FiveHour")) => "window.geminiFiveHour".to_string(),
                (_, true, Some("Weekly")) => "window.claudeWeekly".to_string(),
                (_, true, Some("FiveHour")) => "window.claudeFiveHour".to_string(),
                _ => get_str(bucket, &["displayName", "label"])
                    .map(str::to_string)
                    .unwrap_or_else(|| match kind {
                        Some("Weekly") => "window.7d".to_string(),
                        Some("FiveHour") => "window.5h".to_string(),
                        Some(_) => bucket_id.to_string(),
                        None => {
                            if group_name.is_empty() {
                                bucket_id.to_string()
                            } else {
                                format!("{group_name} · {bucket_id}")
                            }
                        }
                    }),
            };
            let reset = bucket
                .get("resetTime")
                .or_else(|| bucket.get("reset_time"))
                .and_then(parse_instant);
            let id = if group_name.is_empty() {
                bucket_id.to_string()
            } else {
                format!("{group_name}:{bucket_id}")
            };
            snap.windows
                .push(window(&id, &label, (1.0 - remaining) * 100.0, reset, None));
        }
    }
    if snap.windows.is_empty() {
        return Err(ParseError("antigravity quota: no buckets".into()));
    }
    Ok(snap)
}

#[cfg(test)]
mod tests {
    use super::rfc3339_to_unix;

    #[test]
    fn rfc3339_epoch_matches_known_value() {
        // 2023-11-14T22:13:20Z == 1_700_000_000
        assert_eq!(rfc3339_to_unix("2023-11-14T22:13:20Z"), Some(1_700_000_000));
    }

    #[test]
    fn rfc3339_with_offset() {
        // 2023-11-15T00:13:20+02:00 == same instant as 22:13:20Z previous day.
        assert_eq!(
            rfc3339_to_unix("2023-11-15T00:13:20+02:00"),
            Some(1_700_000_000)
        );
    }
}
