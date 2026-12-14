use super::{base, get_f64, get_str, label_for_window_seconds, parse_instant, window, ParseError};
use crate::{Balance, ProviderId, ProviderSnapshot};
use serde_json::Value;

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

    let add_usage =
        |snap: &mut ProviderSnapshot, u: &Value, id: &str, label: &str, secs: Option<u64>| {
            // `limits[]` already carries the detailed 5h/weekly windows;
            // `usage`/`totalQuota` are aggregates of the same windows, so
            // never duplicate a window id that is already present — but
            // merge any missing reset: limits[].detail may omit resetTime
            // while usage carries it, and discarding it lost the countdown.
            if let Some(existing) = snap.windows.iter_mut().find(|w| w.id == id) {
                if existing.resets_at_unix.is_none() {
                    existing.resets_at_unix = u
                        .get("resetTime")
                        .or_else(|| u.get("reset_time"))
                        .and_then(parse_instant);
                }
                return;
            }
            // The API omits `used` when it is 0 (post-reset responses):
            // absent counters read as nothing used yet.
            let (Some(limit), used) =
                (get_f64(u, &["limit"]), get_f64(u, &["used"]).unwrap_or(0.0))
            else {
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
                .push(window(id, label, used / limit * 100.0, reset, secs));
        };

    if let Some(limits) = v.get("limits").and_then(|x| x.as_array()) {
        for (i, lim) in limits.iter().enumerate() {
            // Duration + unit must become real seconds: the panel/widget
            // classify and label windows by `window_seconds` first, so a
            // weekly window without seconds fell back to its opaque
            // `limit-{i}` id and was mislabeled as the 5h window.
            let secs = lim.get("window").and_then(|w| {
                let dur = get_f64(w, &["duration"])?;
                let unit = get_str(w, &["timeUnit"]).unwrap_or("").to_ascii_uppercase();
                Some(match unit.as_str() {
                    "HOUR" | "HOURS" => (dur * 3600.0) as u64,
                    "DAY" | "DAYS" => (dur * 86_400.0) as u64,
                    // Unknown/absent unit: durations arrive in minutes
                    // (300 == the 5h window).
                    _ => dur as u64 * 60,
                })
            });
            let label = secs
                .map(label_for_window_seconds)
                .unwrap_or_else(|| format!("window {}", i + 1));
            let id = match secs {
                Some(18_000) => "5h".to_string(),
                Some(604_800) => "7d".to_string(),
                Some(3_600) => "1h".to_string(),
                Some(86_400) => "1d".to_string(),
                _ => format!("limit-{i}"),
            };
            if let Some(detail) = lim.get("detail") {
                add_usage(&mut snap, detail, &id, &label, secs);
            }
        }
    }
    if let Some(usage) = v.get("usage") {
        add_usage(&mut snap, usage, "5h", "window.5h", Some(18_000));
    }
    if let Some(total) = v.get("totalQuota").or_else(|| v.get("total_quota")) {
        // On this plan the total quota is the weekly quota: when its
        // reset lands 2-8 days out it is the 7-day window, not a generic
        // total (and certainly not another 5h window).
        let reset_in = total
            .get("resetTime")
            .or_else(|| total.get("reset_time"))
            .and_then(parse_instant)
            .map(|r| r - now);
        if reset_in.is_some_and(|d| (2 * 86_400..=8 * 86_400).contains(&d)) {
            add_usage(&mut snap, total, "7d", "window.7d", Some(604_800));
        } else {
            add_usage(&mut snap, total, "total", "window.total", None);
        }
    }
    // Weekly first, 5h below — same order Antigravity shows, regardless
    // of the order the API lists its windows in.
    snap.windows
        .sort_by_key(|w| std::cmp::Reverse(w.window_seconds.unwrap_or(0)));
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
