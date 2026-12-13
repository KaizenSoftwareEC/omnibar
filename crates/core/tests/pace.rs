use core::history::UsageSample;
use core::pace::{compute_pace, PaceState};
use core::{ProviderId, ProviderSnapshot, QuotaWindow, SnapshotStatus};

const NOW: i64 = 1_700_000_000;

fn window(id: &str, used: f64, resets_at: Option<i64>, secs: Option<u64>) -> QuotaWindow {
    QuotaWindow {
        id: id.into(),
        label: id.into(),
        used_percent: used,
        resets_at_unix: resets_at,
        window_seconds: secs,
    }
}

fn snap(w: QuotaWindow) -> ProviderSnapshot {
    ProviderSnapshot {
        provider: ProviderId::Claude,
        account_id: "default".to_string(),
        account_label: None,
        auth_method: None,
        plan: None,
        windows: vec![w],
        balances: vec![],
        status: SnapshotStatus::Ok,
        fetched_at_unix: NOW,
        stale: false,
        detail: None,
        detail_value: None,
    }
}

fn sample(window_id: &str, used: f64, at: i64) -> UsageSample {
    UsageSample {
        provider: ProviderId::Claude,
        account_id: "default".to_string(),
        window_id: window_id.into(),
        window_label: window_id.into(),
        used_percent: used,
        sampled_at_unix: at,
    }
}

fn approx(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn ahead_of_pace_with_slower_burn() {
    // 5h window, 1h left: ideal remaining is 20%, actual 50% → +30 spare.
    let s = snap(window("5h", 50.0, Some(NOW + 3600), Some(18_000)));
    let samples = vec![
        sample("5h", 10.0, NOW - 14_400),
        sample("5h", 30.0, NOW - 7_200),
        sample("5h", 40.0, NOW - 3_600),
    ];
    let reports = compute_pace(&s, &samples, NOW);
    assert_eq!(reports.len(), 1);
    let r = &reports[0];
    assert_eq!(r.state, PaceState::Ahead);
    assert!(
        approx(r.pace_percent.unwrap(), 30.0),
        "pace {:?}",
        r.pace_percent
    );
    assert!(
        approx(r.burn_rate_per_hour.unwrap(), 10.0),
        "rate {:?}",
        r.burn_rate_per_hour
    );
    assert_eq!(r.projected_exhaustion_unix, Some(NOW + 18_000));
    assert_eq!(r.lasts_until_reset, Some(true));
    assert_eq!(r.daily_target_percent, None);
    assert_eq!(r.resets_at_unix, Some(NOW + 3600));
}

#[test]
fn behind_pace_and_projected_to_run_out() {
    // Same window but 95% used: pace -15, burn 15%/h empties in 20 min,
    // before the reset 1h away.
    let s = snap(window("5h", 95.0, Some(NOW + 3600), Some(18_000)));
    let samples = vec![sample("5h", 80.0, NOW - 3600), sample("5h", 95.0, NOW)];
    let r = &compute_pace(&s, &samples, NOW)[0];
    assert_eq!(r.state, PaceState::Behind);
    assert!(approx(r.pace_percent.unwrap(), -15.0));
    assert!(approx(r.burn_rate_per_hour.unwrap(), 15.0));
    assert_eq!(r.projected_exhaustion_unix, Some(NOW + 1200));
    assert_eq!(r.lasts_until_reset, Some(false));
}

#[test]
fn pace_bands_at_boundaries() {
    // Halfway through a 5h window (ideal remaining = 50).
    let at = |used: f64| {
        let s = snap(window("5h", used, Some(NOW + 9000), Some(18_000)));
        compute_pace(&s, &[], NOW)[0].pace_percent.unwrap()
    };
    let state = |used: f64| {
        let s = snap(window("5h", used, Some(NOW + 9000), Some(18_000)));
        compute_pace(&s, &[], NOW)[0].state
    };
    assert!(approx(at(45.0), 5.0));
    assert_eq!(state(45.0), PaceState::Ahead); // >= +5
    assert!(approx(at(50.0), 0.0));
    assert_eq!(state(50.0), PaceState::OnTrack);
    assert!(approx(at(55.0), -5.0));
    assert_eq!(state(55.0), PaceState::Behind); // <= -5
}

#[test]
fn ideal_pace_without_samples_and_unknown_without_anything() {
    // No samples: ideal pace still computable, rate/projection unknown.
    let s = snap(window("5h", 50.0, Some(NOW + 3600), Some(18_000)));
    let r = &compute_pace(&s, &[], NOW)[0];
    assert_eq!(r.state, PaceState::Ahead);
    assert_eq!(r.burn_rate_per_hour, None);
    assert_eq!(r.projected_exhaustion_unix, None);
    assert_eq!(r.lasts_until_reset, None);

    // Neither reset nor samples: nothing to pace against.
    let s = snap(window("mystery", 40.0, None, None));
    let r = &compute_pace(&s, &[], NOW)[0];
    assert_eq!(r.state, PaceState::Unknown);
    assert_eq!(r.pace_percent, None);
    assert_eq!(r.daily_target_percent, None);
}

#[test]
fn exhausted_window_projects_now() {
    let s = snap(window("5h", 100.0, Some(NOW + 3600), Some(18_000)));
    let r = &compute_pace(&s, &[], NOW)[0];
    assert_eq!(r.state, PaceState::Exhausted);
    assert_eq!(r.projected_exhaustion_unix, Some(NOW));
    assert_eq!(r.lasts_until_reset, Some(false));
}

#[test]
fn slope_uses_segment_after_reset_drop() {
    // No reset metadata: the 90→10 drop marks a reset; only the post-drop
    // segment (10% at -8000s → 20% at -1000s) drives the rate.
    let s = snap(window("arr-0", 20.0, None, None));
    let samples = vec![
        sample("arr-0", 80.0, NOW - 10_000),
        sample("arr-0", 90.0, NOW - 9_000),
        sample("arr-0", 10.0, NOW - 8_000),
        sample("arr-0", 20.0, NOW - 1_000),
    ];
    let r = &compute_pace(&s, &samples, NOW)[0];
    let expected_rate = 10.0 / 7_000.0 * 3_600.0;
    assert!(
        approx(r.burn_rate_per_hour.unwrap(), expected_rate),
        "rate {:?}",
        r.burn_rate_per_hour
    );
    assert_eq!(r.projected_exhaustion_unix, Some(NOW + 56_000));
}

#[test]
fn flat_usage_burns_nothing_and_lasts() {
    let s = snap(window("5h", 50.0, Some(NOW + 3600), Some(18_000)));
    let samples = vec![sample("5h", 50.0, NOW - 3600), sample("5h", 50.0, NOW)];
    let r = &compute_pace(&s, &samples, NOW)[0];
    assert!(approx(r.burn_rate_per_hour.unwrap(), 0.0));
    assert_eq!(r.projected_exhaustion_unix, None);
    assert_eq!(r.lasts_until_reset, Some(true));
}

#[test]
fn monthly_daily_target_over_weekdays() {
    // 2024-01-01 00:00 UTC is a Monday. Reset in 10 days → weekdays
    // Jan 1–5 and 8–10 = 8 days. Remaining 50% → 6.25%/weekday.
    const MON: i64 = 1_704_067_200;
    let s = ProviderSnapshot {
        fetched_at_unix: MON,
        ..snap(window(
            "monthly",
            50.0,
            Some(MON + 10 * 86_400),
            Some(2_592_000),
        ))
    };
    let r = &compute_pace(&s, &[], MON)[0];
    assert!(
        approx(r.daily_target_percent.unwrap(), 6.25),
        "daily {:?}",
        r.daily_target_percent
    );
}

#[test]
fn stale_or_non_ok_snapshot_yields_unknown_without_projection() {
    // Would be Behind + runs out if fresh — stale/non-Ok must stay silent.
    let mut stale = snap(window("5h", 95.0, Some(NOW + 3600), Some(18_000)));
    stale.stale = true;
    let smp = vec![sample("5h", 80.0, NOW - 3600), sample("5h", 95.0, NOW)];
    let r = &compute_pace(&stale, &smp, NOW)[0];
    assert_eq!(r.state, PaceState::Unknown);
    assert_eq!(r.pace_percent, None);
    assert_eq!(r.projected_exhaustion_unix, None);
    assert_eq!(r.lasts_until_reset, None);

    let mut down = snap(window("5h", 95.0, Some(NOW + 3600), Some(18_000)));
    down.status = SnapshotStatus::Unavailable;
    let r = &compute_pace(&down, &smp, NOW)[0];
    assert_eq!(r.state, PaceState::Unknown);
    assert_eq!(r.projected_exhaustion_unix, None);
}

#[test]
fn span_gate_is_300s() {
    let s = snap(window("w", 13.0, None, None));
    let r = &compute_pace(
        &s,
        &[sample("w", 10.0, NOW - 299), sample("w", 13.0, NOW)],
        NOW,
    )[0];
    assert_eq!(r.burn_rate_per_hour, None);
    let r = &compute_pace(
        &s,
        &[sample("w", 10.0, NOW - 300), sample("w", 13.0, NOW)],
        NOW,
    )[0];
    assert!(approx(r.burn_rate_per_hour.unwrap(), 36.0));
}

#[test]
fn exact_20pt_drop_is_not_a_reset_boundary() {
    let s = snap(window("w", 50.0, None, None));
    let smp = vec![
        sample("w", 60.0, NOW - 7200),
        sample("w", 40.0, NOW - 3600),
        sample("w", 50.0, NOW),
    ];
    assert!(approx(
        compute_pace(&s, &smp, NOW)[0].burn_rate_per_hour.unwrap(),
        0.0
    ));
    let smp = vec![
        sample("w", 60.0, NOW - 7200),
        sample("w", 39.99, NOW - 3600),
        sample("w", 50.0, NOW),
    ];
    assert!(approx(
        compute_pace(&s, &smp, NOW)[0].burn_rate_per_hour.unwrap(),
        10.01
    ));
}

#[test]
fn noisy_least_squares_slope_hand_computed() {
    // t=0,1000,2000,3000 y=10,12,11,15 -> num 7000 / den 5_000_000 = 5.04 %/h
    let s = snap(window("w", 15.0, None, None));
    let smp = vec![
        sample("w", 10.0, NOW - 3000),
        sample("w", 12.0, NOW - 2000),
        sample("w", 11.0, NOW - 1000),
        sample("w", 15.0, NOW),
    ];
    assert!(approx(
        compute_pace(&s, &smp, NOW)[0].burn_rate_per_hour.unwrap(),
        5.04
    ));
}

#[test]
fn lasts_at_exact_reset_equality_and_past_reset_clamp() {
    let s = snap(window("w", 90.0, Some(NOW + 3600), None));
    let r = &compute_pace(
        &s,
        &[sample("w", 80.0, NOW - 3600), sample("w", 90.0, NOW)],
        NOW,
    )[0];
    assert_eq!(r.projected_exhaustion_unix, Some(NOW + 3600));
    assert_eq!(r.lasts_until_reset, Some(true));
    let s = snap(window("w", 80.0, Some(NOW - 3600), Some(18_000)));
    let r = &compute_pace(&s, &[], NOW)[0];
    assert!(approx(r.pace_percent.unwrap(), 20.0)); // past reset: ideal clamps to 0
}

#[test]
fn monthly_weekdays_across_month_boundary() {
    const WED: i64 = 1_706_659_200; // Wed 2024-01-31 UTC; reset Fri 2024-02-09: 7 weekdays
    let s = ProviderSnapshot {
        fetched_at_unix: WED,
        ..snap(window(
            "monthly",
            30.0,
            Some(WED + 9 * 86_400),
            Some(2_592_000),
        ))
    };
    assert!(approx(
        compute_pace(&s, &[], WED)[0].daily_target_percent.unwrap(),
        10.0
    ));
}

#[test]
fn samples_from_other_windows_do_not_contaminate_slope() {
    // Interleaved foreign samples (other window/provider, wild values) must
    // not skew the target window's slope or projection.
    let s = snap(window("5h", 50.0, Some(NOW + 3600), Some(18_000)));
    let mut samples = vec![
        sample("5h", 10.0, NOW - 14_400),
        sample("5h", 30.0, NOW - 7_200),
        sample("5h", 40.0, NOW - 3_600),
    ];
    let mut foreign = sample("7d", 99.0, NOW - 7_200);
    foreign.provider = ProviderId::Kimi;
    samples.push(foreign);
    samples.push(sample("7d", 1.0, NOW - 1000));
    let r = &compute_pace(&s, &samples, NOW)[0];
    assert!(
        approx(r.burn_rate_per_hour.unwrap(), 10.0),
        "rate {:?}",
        r.burn_rate_per_hour
    );
    assert_eq!(r.projected_exhaustion_unix, Some(NOW + 18_000));
}

#[test]
fn weekday_partial_today_counts_and_past_reset_has_no_target() {
    const MON: i64 = 1_704_067_200; // Mon 2024-01-01 00:00 UTC
    let midday = MON + 18 * 3600; // Monday 18:00 — today counts as a full weekday
    let s = ProviderSnapshot {
        fetched_at_unix: midday,
        ..snap(window(
            "monthly",
            50.0,
            Some(midday + 6 * 86_400),
            Some(2_592_000),
        ))
    };
    // Days Mon..Sun (reset at next Mon 18:00): weekdays Mon-Fri = 5.
    let r = &compute_pace(&s, &[], midday)[0];
    assert!(
        approx(r.daily_target_percent.unwrap(), 10.0),
        "daily {:?}",
        r.daily_target_percent
    );

    // Reset already past: no daily target.
    let s = snap(window("monthly", 50.0, Some(MON - 3600), Some(2_592_000)));
    let r = &compute_pace(&s, &[], MON)[0];
    assert_eq!(r.daily_target_percent, None);
}

#[test]
fn far_future_reset_daily_target_uses_capped_weekday_count() {
    // weekday_count caps its scan at 400 days, so a reset 10 years out
    // divides remaining by the weekdays in the first 400 days (~286),
    // inflating the daily target vs a true 10-year spread. Pin the cap.
    let s = snap(window(
        "monthly",
        0.0,
        Some(NOW + 3650 * 86_400),
        Some(2_592_000),
    ));
    let r = &compute_pace(&s, &[], NOW)[0];
    let daily = r.daily_target_percent.expect("daily target");
    assert!(
        daily > 100.0 / 3650.0,
        "cap should inflate daily target, got {daily}"
    );
    assert!(daily < 1.0, "sanity bound, got {daily}");
}
