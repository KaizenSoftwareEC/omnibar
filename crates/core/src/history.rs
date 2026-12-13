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
/// a torn last write must not break startup).
pub fn parse_history_lines(content: &str) -> Vec<UsageSample> {
    let mut out = Vec::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(sample) = serde_json::from_str::<UsageSample>(line) {
            upsert_sample(&mut out, sample);
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct DayDelta {
    pub day_start_unix: i64,
    pub delta_percent: f64,
}

/// Usage change (percentage points) for the last 7 UTC days for one window.
/// Baseline of a day = last sample before that day (or its first sample).
/// Window resets make later deltas clamp at >= 0 instead of going negative.
pub fn daily_deltas(
    samples: &[UsageSample],
    provider: ProviderId,
    account_id: &str,
    window_id: &str,
    now_unix: i64,
) -> Vec<DayDelta> {
    let today_start = now_unix.div_euclid(86_400) * 86_400;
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
        let delta = match (prev, in_day.first(), in_day.last()) {
            (_, Some(first), Some(last)) => {
                // No prior sample: baseline is this day's first sample, never 0.
                let base = prev.map(|p| p.used_percent).unwrap_or(first.used_percent);
                (last.used_percent - base).max(0.0)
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
}
