//! Provider response parsers: pure `Value -> ProviderSnapshot`, no network.
//!
//! Endpoint/field shapes are modeled on the reference implementations
//! (Win-CodexBar, KimiCodeBar-Windows, ai-usage-dashboard — all MIT).
//! These are undocumented provider APIs and can change; parsers fail closed
//! with [`ParseError`] instead of guessing, and the app then shows the
//! last-known-good snapshot marked stale.

use crate::{ProviderId, ProviderSnapshot, QuotaWindow, SnapshotStatus};
use serde_json::Value;

#[derive(Debug)]
pub struct ParseError(pub String);
impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "parse error: {}", self.0)
    }
}
impl std::error::Error for ParseError {}

pub(super) fn as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

pub(super) fn get_f64(obj: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|k| obj.get(k).and_then(as_f64))
}

pub(super) fn get_str<'a>(obj: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| obj.get(k).and_then(|v| v.as_str()))
}

/// Epoch seconds from a number (sec or ms), numeric string, or RFC3339 string.
pub(super) fn parse_instant(v: &Value) -> Option<i64> {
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

pub(super) fn norm_epoch(n: i64) -> Option<i64> {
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
pub(super) fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = y_adj - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub(super) fn window(
    id: &str,
    label: &str,
    used: f64,
    reset: Option<i64>,
    secs: Option<u64>,
) -> QuotaWindow {
    QuotaWindow {
        id: id.to_string(),
        label: label.to_string(),
        used_percent: used.clamp(0.0, 100.0),
        resets_at_unix: reset,
        window_seconds: secs,
    }
}

pub(super) fn base(provider: ProviderId, now: i64) -> ProviderSnapshot {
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

pub(super) fn label_for_window_seconds(secs: u64) -> String {
    // Canonical durations use i18n keys; the UI translates `window.*`.
    match secs {
        18000 => "window.5h".into(),
        604800 => "window.7d".into(),
        2_592_000 => "window.monthly".into(),
        3600 => "window.1h".into(),
        86400 => "window.1d".into(),
        s if s % 86400 == 0 => format!("{} day", s / 86400),
        s if s % 3600 == 0 => format!("{} hour", s / 3600),
        s => format!("{}s", s),
    }
}

mod antigravity;
mod claude;
mod codex;
mod kimi;

pub use antigravity::parse_antigravity_quota;
pub use claude::parse_claude_usage;
pub use codex::parse_codex_usage;
pub use kimi::parse_kimi_usage;
