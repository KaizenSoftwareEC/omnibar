//! Locally sampled usage history (sanitized percentages only, never secrets).
//!
//! OmniBar records one sample per quota window on every successful refresh.
//! This powers the 24h trend chart and daily usage deltas WITHOUT reading any
//! provider CLI logs — sampling comes from OmniBar's own auth/API calls.

use crate::ProviderId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageSample {
    pub provider: ProviderId,
    /// Owning account ("default" for legacy lines without the field).
    #[serde(default = "crate::default_account_id")]
    pub account_id: String,
    pub window_id: String,
    pub window_label: String,
    /// 0..=100
    pub used_percent: f64,
    pub sampled_at_unix: i64,
}

/// Insert or replace: samples for the same provider+window less than a
/// minute apart collapse into one (manual refresh spam must not flood disk).
/// Returns `true` when a new sample was inserted, `false` when it collapsed
/// into the previous one — callers persisting to disk use this to skip
/// appending a duplicate line for the collapsed case.
pub fn upsert_sample(samples: &mut Vec<UsageSample>, sample: UsageSample) -> bool {
    if let Some(last) = samples.iter_mut().rev().find(|s| {
        s.provider == sample.provider
            && s.account_id == sample.account_id
            && s.window_id == sample.window_id
            && sample.sampled_at_unix - s.sampled_at_unix < 60
    }) {
        last.used_percent = sample.used_percent;
        last.window_label = sample.window_label;
        last.sampled_at_unix = sample.sampled_at_unix;
        return false;
    }
    samples.push(sample);
    true
}

pub fn prune_old(samples: &mut Vec<UsageSample>, now_unix: i64, retention_secs: i64) {
    let cutoff = now_unix - retention_secs;
    samples.retain(|s| s.sampled_at_unix >= cutoff);
}

/// Parse JSONL history file content, skipping malformed lines (fail-soft:
/// a torn last write must not break startup). Lines are appended
/// chronologically, so the collapse candidate for a sample is always the
/// last occurrence of its (provider, account, window) key; an index map
/// keeps the parse O(n) instead of a reverse scan per line.
pub fn parse_history_lines(content: &str) -> Vec<UsageSample> {
    let mut out: Vec<UsageSample> = Vec::new();
    let mut last_at: std::collections::HashMap<(ProviderId, String, String), usize> =
        std::collections::HashMap::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(sample) = serde_json::from_str::<UsageSample>(line) {
            let key = (
                sample.provider,
                sample.account_id.clone(),
                sample.window_id.clone(),
            );
            match last_at.get(&key) {
                Some(&idx) if sample.sampled_at_unix - out[idx].sampled_at_unix < 60 => {
                    out[idx].used_percent = sample.used_percent;
                    out[idx].window_label = sample.window_label;
                    out[idx].sampled_at_unix = sample.sampled_at_unix;
                }
                _ => {
                    last_at.insert(key, out.len());
                    out.push(sample);
                }
            }
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct DayDelta {
    pub day_start_unix: i64,
    pub delta_percent: f64,
}

/// Start (unix seconds) of the local calendar day containing `now_unix`
/// for a fixed UTC offset in seconds (e.g. -18_000 for Windows UTC-5).
pub fn local_day_start_unix(now_unix: i64, utc_offset_secs: i32) -> i64 {
    let off = i64::from(utc_offset_secs);
    (now_unix + off).div_euclid(86_400) * 86_400 - off
}

/// Drops of at least this many percentage points are treated as a window
/// reset rather than API float jitter.
const RESET_DROP_PERCENT: f64 = 5.0;

/// Consumption (percentage points) for the last 7 UTC days for one window.
/// Baseline of a day = last sample before that day (or its first sample).
/// Positive steps are summed across intraday window resets so a reset never
/// erases earlier consumption; small dips (< 5 pt) are ignored as jitter.
pub fn daily_deltas(
    samples: &[UsageSample],
    provider: ProviderId,
    account_id: &str,
    window_id: &str,
    now_unix: i64,
) -> Vec<DayDelta> {
    daily_deltas_in_tz(samples, provider, account_id, window_id, now_unix, 0)
}

/// Same as [`daily_deltas`] but bucketed at local midnight for the host's
/// Windows timezone offset (`utc_offset_secs`).
pub fn daily_deltas_in_tz(
    samples: &[UsageSample],
    provider: ProviderId,
    account_id: &str,
    window_id: &str,
    now_unix: i64,
    utc_offset_secs: i32,
) -> Vec<DayDelta> {
    let today_start = local_day_start_unix(now_unix, utc_offset_secs);
    let mut series: Vec<&UsageSample> = samples
        .iter()
        .filter(|s| {
            s.provider == provider && s.account_id == account_id && s.window_id == window_id
        })
        .collect();
    series.sort_by_key(|s| s.sampled_at_unix);

    let mut out = Vec::with_capacity(7);
    for ago in (0..7).rev() {
        let day_start = today_start - ago * 86_400;
        let day_end = day_start + 86_400;
        let prev = series.iter().rev().find(|s| s.sampled_at_unix < day_start);
        let in_day: Vec<&&UsageSample> = series
            .iter()
            .filter(|s| s.sampled_at_unix >= day_start && s.sampled_at_unix < day_end)
            .collect();
        let delta = match (prev, in_day.first()) {
            (_, Some(first)) => {
                // No prior sample: baseline is this day's first sample, never 0.
                let mut peak = prev.map(|p| p.used_percent).unwrap_or(first.used_percent);
                let mut total = 0.0;
                for s in &in_day {
                    let pct = s.used_percent;
                    if pct + RESET_DROP_PERCENT < peak {
                        // Window reset within the day: start a fresh segment.
                        peak = pct;
                    } else if pct > peak {
                        total += pct - peak;
                        peak = pct;
                    }
                }
                total
            }
            _ => 0.0,
        };
        out.push(DayDelta {
            day_start_unix: day_start,
            delta_percent: delta,
        });
    }
    out
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub fn samples_to_csv(samples: &[UsageSample]) -> String {
    let mut out = String::from("sampled_at_unix,provider,window_id,window_label,used_percent\n");
    for s in samples {
        out.push_str(&format!(
            "{},{},{},{},{}\n",
            s.sampled_at_unix,
            s.provider.vault_id(),
            csv_escape(&s.window_id),
            csv_escape(&s.window_label),
            s.used_percent
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_sample_reports_collapse_vs_insert() {
        let mut samples = Vec::new();
        let first = UsageSample {
            provider: ProviderId::Kimi,
            account_id: "default".to_string(),
            window_id: "5h".into(),
            window_label: "window.5h".into(),
            used_percent: 10.0,
            sampled_at_unix: 1000,
        };
        assert!(upsert_sample(&mut samples, first));
        // Same provider+account+window <60s later collapses in place.
        let dup = UsageSample {
            provider: ProviderId::Kimi,
            account_id: "default".to_string(),
            window_id: "5h".into(),
            window_label: "window.5h".into(),
            used_percent: 10.0,
            sampled_at_unix: 1030,
        };
        assert!(!upsert_sample(&mut samples, dup));
        assert_eq!(samples.len(), 1);
        assert_eq!(samples[0].sampled_at_unix, 1030);
        // >=60s later is a new sample.
        let later = UsageSample {
            sampled_at_unix: 1100,
            ..UsageSample {
                provider: ProviderId::Kimi,
                account_id: "default".to_string(),
                window_id: "5h".into(),
                window_label: "window.5h".into(),
                used_percent: 12.0,
                sampled_at_unix: 0,
            }
        };
        assert!(upsert_sample(&mut samples, later));
        assert_eq!(samples.len(), 2);
    }

    #[test]
    fn parse_history_lines_collapses_within_a_minute() {
        let mk = |pct: f64, at: i64| {
            serde_json::to_string(&UsageSample {
                provider: ProviderId::Kimi,
                account_id: "default".to_string(),
                window_id: "5h".into(),
                window_label: "window.5h".into(),
                used_percent: pct,
                sampled_at_unix: at,
            })
            .unwrap()
        };
        let content = format!(
            "{}\n{}\n{}\n",
            mk(10.0, 1000),
            mk(20.0, 1030),
            mk(30.0, 1200)
        );
        let parsed = parse_history_lines(&content);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].used_percent, 20.0);
        assert_eq!(parsed[0].sampled_at_unix, 1030);
        assert_eq!(parsed[1].used_percent, 30.0);
    }

    #[test]
    fn parse_history_lines_skips_garbage() {
        let line = serde_json::to_string(&UsageSample {
            provider: ProviderId::Kimi,
            account_id: "default".to_string(),
            window_id: "5h".into(),
            window_label: "window.5h".into(),
            used_percent: 10.0,
            sampled_at_unix: 1000,
        })
        .unwrap();
        let parsed = parse_history_lines(&format!("{line}\nnot json\n\n{line}\n"));
        assert_eq!(parsed.len(), 1);
    }

    #[test]
    fn parse_history_lines_skips_removed_provider_ids() {
        let kimi = serde_json::to_string(&UsageSample {
            provider: ProviderId::Kimi,
            account_id: "default".to_string(),
            window_id: "5h".into(),
            window_label: "window.5h".into(),
            used_percent: 10.0,
            sampled_at_unix: 1000,
        })
        .unwrap();
        let removed = r#"{"provider":"opencode","account_id":"acc-1","window_id":"5h","window_label":"5h","used_percent":40.0,"sampled_at_unix":1000}"#;
        let parsed = parse_history_lines(&format!("{removed}\n{kimi}\n{removed}"));
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].provider, ProviderId::Kimi);
    }
}
