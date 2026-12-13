//! Pace/burndown over OmniBar's own sampled history (ROADMAP §7).
//!
//! For each quota window we compare the actual remaining percent against
//! the ideal linear depletion to zero at reset ("pace"), estimate the
//! current burn rate from a least-squares slope over the current window
//! segment, and project when the window would run dry at that rate.
//! Everything derives from sanitized snapshots + local samples — no
//! provider CLI logs are ever read (project S3 decision).

use crate::history::UsageSample;
use crate::{ProviderId, ProviderSnapshot, SnapshotStatus};

/// Pace band in percentage points: at or beyond ±5 the state is Ahead/Behind.
pub const PACE_BAND_PERCENT: f64 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaceState {
    /// Burning slower than ideal: spare quota at reset ("en reserva").
    Ahead,
    /// Within the pace band of the ideal line.
    OnTrack,
    /// Burning faster than ideal ("en déficit") or projected dry before reset.
    Behind,
    /// Remaining percent already at zero.
    Exhausted,
    /// Not enough data (no reset metadata and no usable sample slope).
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PaceReport {
    pub provider: ProviderId,
    pub account_id: String,
    pub window_id: String,
    /// Snapshot remaining percent (0..=100).
    pub remaining_percent: f64,
    /// Actual minus ideal remaining at `now`; positive means spare quota.
    pub pace_percent: Option<f64>,
    pub state: PaceState,
    /// Least-squares burn rate in percent per hour, when computable.
    pub burn_rate_per_hour: Option<f64>,
    /// Unix time the window would hit 0% at the current burn rate.
    pub projected_exhaustion_unix: Option<i64>,
    /// Whether the projection reaches the reset (true) or runs dry first.
    pub lasts_until_reset: Option<bool>,
    /// Remaining percent to spend per weekday until reset (monthly windows).
    pub daily_target_percent: Option<f64>,
    pub resets_at_unix: Option<i64>,
}

pub fn compute_pace(
    snap: &ProviderSnapshot,
    samples: &[UsageSample],
    now_unix: i64,
) -> Vec<PaceReport> {
    // Freshness gate, mirroring the alert engine: stale or non-Ok snapshots
    // never produce a pace state or projection (and therefore can never
    // fire a predictive pace alert from outdated remaining quota).
    if !matches!(snap.status, SnapshotStatus::Ok) || snap.stale {
        return snap
            .windows
            .iter()
            .map(|w| PaceReport {
                provider: snap.provider,
                account_id: snap.account_id.clone(),
                window_id: w.id.clone(),
                remaining_percent: w.remaining_percent(),
                pace_percent: None,
                state: PaceState::Unknown,
                burn_rate_per_hour: None,
                projected_exhaustion_unix: None,
                lasts_until_reset: None,
                daily_target_percent: None,
                resets_at_unix: w.resets_at_unix,
            })
            .collect();
    }
    snap.windows
        .iter()
        .map(|w| pace_one(snap.provider, &snap.account_id, w, samples, now_unix))
        .collect()
}

fn pace_one(
    provider: ProviderId,
    account_id: &str,
    window: &crate::QuotaWindow,
    samples: &[UsageSample],
    now: i64,
) -> PaceReport {
    let remaining = window.remaining_percent();
    let resets = window.resets_at_unix;
    let secs = window.window_seconds;

    // Ideal remaining: linear depletion to zero at reset.
    let pace_percent = match (resets, secs) {
        (Some(r), Some(s)) if s > 0 => {
            let start = r - s as i64;
            let elapsed = (now - start).clamp(0, s as i64);
            let ideal = 100.0 * (1.0 - elapsed as f64 / s as f64);
            Some(remaining - ideal)
        }
        _ => None,
    };

    // Current-window segment: since the window start when known, else after
    // the last >20pt drop (a reset boundary in the sample stream).
    let mut series: Vec<&UsageSample> = samples
        .iter()
        .filter(|s| {
            s.provider == provider
                && s.account_id == account_id
                && s.window_id == window.id
                && s.sampled_at_unix <= now
        })
        .collect();
    series.sort_by_key(|s| s.sampled_at_unix);
    let segment: &[&UsageSample] = match (resets, secs) {
        (Some(r), Some(s)) if s > 0 => {
            let start = r - s as i64;
            let cut = series.partition_point(|x| x.sampled_at_unix < start);
            &series[cut..]
        }
        _ => {
            let mut cut = 0;
            for i in 1..series.len() {
                if series[i].used_percent < series[i - 1].used_percent - 20.0 {
                    cut = i;
                }
            }
            &series[cut..]
        }
    };

    // Least-squares slope (percent per second) over the segment.
    let rate_per_sec: Option<f64> = if segment.len() >= 2 {
        let span =
            segment.last().unwrap().sampled_at_unix - segment.first().unwrap().sampled_at_unix;
        if span >= 300 {
            let t0 = segment.first().unwrap().sampled_at_unix as f64;
            let n = segment.len() as f64;
            let xs: Vec<f64> = segment
                .iter()
                .map(|s| s.sampled_at_unix as f64 - t0)
                .collect();
            let ys: Vec<f64> = segment.iter().map(|s| s.used_percent).collect();
            let mx = xs.iter().sum::<f64>() / n;
            let my = ys.iter().sum::<f64>() / n;
            let num: f64 = xs.iter().zip(&ys).map(|(x, y)| (x - mx) * (y - my)).sum();
            let den: f64 = xs.iter().map(|x| (x - mx) * (x - mx)).sum();
            if den > 0.0 {
                Some((num / den).max(0.0))
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    let projected = if remaining <= 0.0 {
        Some(now)
    } else {
        rate_per_sec
            .filter(|r| *r > 1e-12)
            .map(|r| now + (remaining / r).round() as i64)
    };
    let lasts = resets.and_then(|r| match projected {
        Some(p) => Some(p >= r),
        None => rate_per_sec.map(|_| true),
    });

    let is_monthly = secs.is_some_and(|s| s >= 14 * 86_400)
        || format!("{} {}", window.id, window.label)
            .to_lowercase()
            .contains("month");
    let daily_target = if is_monthly {
        resets.and_then(|r| {
            let days = weekday_count(now, r);
            if days > 0 {
                Some(remaining / days as f64)
            } else {
                None
            }
        })
    } else {
        None
    };

    let state = if remaining <= 0.0 {
        PaceState::Exhausted
    } else if let Some(p) = pace_percent {
        if p >= PACE_BAND_PERCENT {
            PaceState::Ahead
        } else if p <= -PACE_BAND_PERCENT {
            PaceState::Behind
        } else {
            PaceState::OnTrack
        }
    } else {
        match lasts {
            Some(false) => PaceState::Behind,
            Some(true) => PaceState::OnTrack,
            None => PaceState::Unknown,
        }
    };

    PaceReport {
        provider,
        account_id: account_id.to_string(),
        window_id: window.id.clone(),
        remaining_percent: remaining,
        pace_percent,
        state,
        burn_rate_per_hour: rate_per_sec.map(|r| r * 3600.0),
        projected_exhaustion_unix: projected,
        lasts_until_reset: lasts,
        daily_target_percent: daily_target,
        resets_at_unix: resets,
    }
}

/// Count Mon–Fri UTC days in [from_day_start, to). Day 0 (1970-01-01) was a
/// Thursday: ((days + 3) mod 7) yields Mon=0..Sun=6, so weekdays are ≤ 4.
fn weekday_count(from_unix: i64, to_unix: i64) -> u32 {
    if to_unix <= from_unix {
        return 0;
    }
    let mut count = 0u32;
    let mut day = from_unix.div_euclid(86_400) * 86_400;
    // At most ~400 days of a monthly window; the cap only guards bad data.
    for _ in 0..400 {
        if day >= to_unix {
            break;
        }
        let dow = (day.div_euclid(86_400) + 3).rem_euclid(7);
        if dow <= 4 {
            count += 1;
        }
        day += 86_400;
    }
    count
}
