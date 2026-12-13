use super::{base, get_f64, get_str, parse_instant, window, ParseError};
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

    let add_usage = |snap: &mut ProviderSnapshot, u: &Value, id: &str, label: &str| {
        // The API omits `used` when it is 0 (post-reset responses):
        // absent counters read as nothing used yet.
        let (Some(limit), used) = (get_f64(u, &["limit"]), get_f64(u, &["used"]).unwrap_or(0.0))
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
