use core::history::{daily_deltas, prune_old, samples_to_csv, upsert_sample, UsageSample};
use core::ProviderId;

fn sample(provider: ProviderId, window: &str, used: f64, at: i64) -> UsageSample {
    UsageSample {
        provider,
        account_id: "default".to_string(),
        window_id: window.into(),
        window_label: format!("label-{window}"),
        used_percent: used,
        sampled_at_unix: at,
    }
}

#[test]
fn upsert_dedupes_samples_within_one_minute() {
    let mut v = Vec::new();
    upsert_sample(&mut v, sample(ProviderId::Kimi, "5h", 10.0, 1000));
    upsert_sample(&mut v, sample(ProviderId::Kimi, "5h", 12.0, 1030));
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].used_percent, 12.0);
    upsert_sample(&mut v, sample(ProviderId::Kimi, "5h", 15.0, 1200));
    assert_eq!(v.len(), 2);
    // Different window / provider never dedupe together.
    upsert_sample(&mut v, sample(ProviderId::Kimi, "7d", 15.0, 1200));
    upsert_sample(&mut v, sample(ProviderId::Claude, "5h", 15.0, 1200));
    assert_eq!(v.len(), 4);
}

#[test]
fn prune_old_drops_samples_beyond_retention() {
    let mut v = vec![
        sample(ProviderId::Claude, "5h", 10.0, 0),
        sample(ProviderId::Claude, "5h", 20.0, 2_900_000),
    ];
    prune_old(&mut v, 200_000, 30 * 86_400);
    assert_eq!(v.len(), 2); // both within 30d of t=200000? 0 is 200000s ago < 30d
    prune_old(&mut v, 3_000_000, 30 * 86_400);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].used_percent, 20.0);
}

#[test]
fn daily_deltas_use_last_sample_before_day_as_baseline() {
    let day = 1_699_920_000; // 2023-11-14T00:00:00Z
    let samples = vec![
        sample(ProviderId::Codex, "7d", 40.0, day - 3600), // yesterday last
        sample(ProviderId::Codex, "7d", 44.0, day + 3600),
        sample(ProviderId::Codex, "7d", 47.5, day + 7200), // today last
    ];
    let deltas = daily_deltas(&samples, ProviderId::Codex, "default", "7d", day + 7200);
    assert_eq!(deltas.len(), 7);
    let today = deltas.last().unwrap();
    assert_eq!(today.day_start_unix, day);
    assert!((today.delta_percent - 7.5).abs() < 1e-9);
    // Days with no samples report zero, never negative.
    assert!(deltas[..6].iter().all(|d| d.delta_percent == 0.0));
}

#[test]
fn daily_deltas_sum_consumption_across_intraday_resets() {
    let day = 1_699_920_000; // 2023-11-14T00:00:00Z
    let samples = vec![
        sample(ProviderId::Kimi, "7d", 5.0, day - 3600), // yesterday last
        sample(ProviderId::Kimi, "7d", 6.0, day + 60),
        sample(ProviderId::Kimi, "7d", 0.0, day + 3600), // window reset
        sample(ProviderId::Kimi, "7d", 40.0, day + 7200),
        sample(ProviderId::Kimi, "7d", 0.0, day + 9000), // second reset
        sample(ProviderId::Kimi, "7d", 25.0, day + 10_000),
    ];
    let deltas = daily_deltas(&samples, ProviderId::Kimi, "default", "7d", day + 10_000);
    // (6 - 5) + (40 - 0) + (25 - 0) = 66 points consumed today, not 25 - 5 = 20.
    assert!((deltas.last().unwrap().delta_percent - 66.0).abs() < 1e-9);
}

#[test]
fn daily_deltas_ignore_small_float_jitter_without_double_counting() {
    let day = 1_699_920_000;
    let samples = vec![
        sample(ProviderId::Antigravity, "7d", 40.0, day - 3600),
        sample(ProviderId::Antigravity, "7d", 40.6, day + 60),
        sample(ProviderId::Antigravity, "7d", 40.2, day + 120), // float jitter
        sample(ProviderId::Antigravity, "7d", 41.0, day + 180),
    ];
    let deltas = daily_deltas(
        &samples,
        ProviderId::Antigravity,
        "default",
        "7d",
        day + 180,
    );
    assert!((deltas.last().unwrap().delta_percent - 1.0).abs() < 1e-9);
}

#[test]
fn csv_export_has_header_and_escapes_labels() {
    let samples = vec![UsageSample {
        provider: ProviderId::Kimi,
        account_id: "default".to_string(),
        window_id: "5h".into(),
        window_label: "5, hour".into(),
        used_percent: 12.5,
        sampled_at_unix: 1_700_000_000,
    }];
    let csv = samples_to_csv(&samples);
    assert!(csv.starts_with("sampled_at_unix,provider,window_id,window_label,used_percent"));
    assert!(csv.contains("\"5, hour\""));
    assert!(csv.contains("12.5"));
}
