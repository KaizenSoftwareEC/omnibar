//! Multi-account identity (ROADMAP §4): snapshots, history samples, pace
//! and alerts are keyed by (provider, account), with legacy data defaulting
//! to the "default" account so existing installs migrate transparently.

use core::alerts::{evaluate_credential, AlertConfig, AlertEvent, AlertState};
use core::history::{daily_deltas, upsert_sample, UsageSample};
use core::pace::compute_pace;
use core::{ProviderId, ProviderSnapshot, QuotaWindow, SnapshotStatus};

const NOW: i64 = 1_700_000_000;

fn snap(provider: ProviderId, account: &str, used: f64) -> ProviderSnapshot {
    ProviderSnapshot {
        provider,
        account_id: account.to_string(),
        account_label: None,
        auth_method: None,
        plan: None,
        windows: vec![QuotaWindow {
            id: "5h".into(),
            label: "5h".into(),
            used_percent: used,
            resets_at_unix: Some(NOW + 3600),
            window_seconds: Some(18_000),
        }],
        balances: vec![],
        status: SnapshotStatus::Ok,
        fetched_at_unix: NOW,
        stale: false,
        detail: None,
        detail_value: None,
    }
}

fn sample(provider: ProviderId, account: &str, window: &str, used: f64, at: i64) -> UsageSample {
    UsageSample {
        provider,
        account_id: account.to_string(),
        window_id: window.into(),
        window_label: window.into(),
        used_percent: used,
        sampled_at_unix: at,
    }
}

#[test]
fn legacy_snapshot_json_defaults_to_default_account() {
    let json = r#"{
        "provider": "claude",
        "plan": null,
        "windows": [],
        "balances": [],
        "status": {"kind": "ok"},
        "fetched_at_unix": 1700000000,
        "stale": false,
        "detail": null,
        "detail_value": null
    }"#;
    let snap: ProviderSnapshot = serde_json::from_str(json).expect("legacy snapshot parses");
    assert_eq!(snap.account_id, "default");
    assert_eq!(snap.account_label, None);

    // Legacy history lines (no account_id field) parse as "default" too.
    let line = r#"{"provider":"kimi","window_id":"5h","window_label":"5h","used_percent":10.0,"sampled_at_unix":1700000000}"#;
    let parsed = core::history::parse_history_lines(line);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].account_id, "default");
}

#[test]
fn history_upsert_separates_accounts() {
    let mut samples = Vec::new();
    upsert_sample(
        &mut samples,
        sample(ProviderId::Kimi, "acc1", "5h", 10.0, NOW),
    );
    // Same provider+window, different account, 30s later: separate entry.
    upsert_sample(
        &mut samples,
        sample(ProviderId::Kimi, "acc2", "5h", 20.0, NOW + 30),
    );
    assert_eq!(samples.len(), 2);
    // Same account within a minute collapses and updates in place.
    upsert_sample(
        &mut samples,
        sample(ProviderId::Kimi, "acc1", "5h", 15.0, NOW + 30),
    );
    assert_eq!(samples.len(), 2);
    assert_eq!(samples[0].used_percent, 15.0);
    assert_eq!(samples[1].used_percent, 20.0);
}

#[test]
fn daily_deltas_are_per_account() {
    let today = NOW.div_euclid(86_400) * 86_400;
    let samples = vec![
        sample(ProviderId::Codex, "acc1", "7d", 10.0, today - 3600),
        sample(ProviderId::Codex, "acc1", "7d", 80.0, today + 3600),
        sample(ProviderId::Codex, "acc2", "7d", 10.0, today - 3600),
        sample(ProviderId::Codex, "acc2", "7d", 12.0, today + 3600),
    ];
    let d1 = daily_deltas(&samples, ProviderId::Codex, "acc1", "7d", NOW);
    let d2 = daily_deltas(&samples, ProviderId::Codex, "acc2", "7d", NOW);
    assert_eq!(d1.last().unwrap().delta_percent, 70.0);
    assert_eq!(d2.last().unwrap().delta_percent, 2.0);
}

#[test]
fn pace_ignores_other_account_samples() {
    let s = snap(ProviderId::Claude, "acc2", 50.0);
    let samples = vec![
        sample(ProviderId::Claude, "acc1", "5h", 0.0, NOW - 3600),
        sample(ProviderId::Claude, "acc1", "5h", 90.0, NOW),
        sample(ProviderId::Claude, "acc2", "5h", 50.0, NOW - 3600),
        sample(ProviderId::Claude, "acc2", "5h", 50.0, NOW),
    ];
    let r = &compute_pace(&s, &samples, NOW)[0];
    assert_eq!(r.account_id, "acc2");
    assert_eq!(r.burn_rate_per_hour, Some(0.0));
    assert_eq!(r.projected_exhaustion_unix, None);
}

#[test]
fn alerts_track_accounts_independently() {
    let mut state = AlertState::default();
    let snaps = vec![
        snap(ProviderId::Claude, "acc1", 90.0),
        snap(ProviderId::Claude, "acc2", 90.0),
    ];
    let events = state.evaluate(&snaps, &AlertConfig::default(), NOW);
    assert_eq!(events.len(), 2);
    let mut accounts: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            AlertEvent::ThresholdBreach { account_id, .. } => Some(account_id.as_str()),
            _ => None,
        })
        .collect();
    accounts.sort();
    assert_eq!(accounts, vec!["acc1", "acc2"]);
    // No refire for either account on identical data.
    assert!(state
        .evaluate(&snaps, &AlertConfig::default(), NOW)
        .is_empty());

    // Credential-expiry dedup is per account too.
    let exp = NOW + 3 * 86_400;
    let warn = 7 * 86_400;
    assert_eq!(
        evaluate_credential(&mut state, ProviderId::Kimi, "acc1", Some(exp), NOW, warn).len(),
        1
    );
    assert_eq!(
        evaluate_credential(&mut state, ProviderId::Kimi, "acc2", Some(exp), NOW, warn).len(),
        1
    );
    assert!(
        evaluate_credential(&mut state, ProviderId::Kimi, "acc1", Some(exp), NOW, warn).is_empty()
    );
}

#[test]
fn evaluate_pace_and_legacy_daily_per_account() {
    use core::pace::{PaceReport, PaceState};
    let mk = |acct: &str| PaceReport {
        provider: ProviderId::Kimi,
        account_id: acct.into(),
        window_id: "5h".into(),
        remaining_percent: 10.0,
        pace_percent: Some(-20.0),
        state: PaceState::Behind,
        burn_rate_per_hour: Some(5.0),
        projected_exhaustion_unix: Some(NOW + 100),
        lasts_until_reset: Some(false),
        daily_target_percent: None,
        resets_at_unix: Some(NOW + 3600),
    };
    let mut st = AlertState::default();
    assert_eq!(st.evaluate_pace(&[mk("acc1"), mk("acc2")]).len(), 2);
    assert!(st.evaluate_pace(&[mk("acc1"), mk("acc2")]).is_empty());
    // Legacy history lines (no account_id) pace against "default" only.
    let line = r#"{"provider":"kimi","window_id":"5h","window_label":"5h","used_percent":10.0,"sampled_at_unix":1699920000}"#;
    let mut parsed = core::history::parse_history_lines(line);
    let today = NOW.div_euclid(86_400) * 86_400;
    parsed[0].sampled_at_unix = today - 3600;
    parsed.push(UsageSample {
        sampled_at_unix: today + 3600,
        used_percent: 60.0,
        ..parsed[0].clone()
    });
    assert_eq!(
        daily_deltas(&parsed, ProviderId::Kimi, "default", "5h", NOW)
            .last()
            .unwrap()
            .delta_percent,
        50.0
    );
    assert_eq!(
        daily_deltas(&parsed, ProviderId::Kimi, "acc-x", "5h", NOW)
            .last()
            .unwrap()
            .delta_percent,
        0.0
    );
}

#[test]
fn sort_snapshots_by_order_applies_global_registry_order() {
    // Cross-provider order comes from the explicit order list; unknown
    // snapshots keep their relative position after all ordered ones.
    let mut snaps = vec![
        snap(ProviderId::Antigravity, "acc-1", 10.0),
        snap(ProviderId::Antigravity, "default", 20.0),
        snap(ProviderId::Kimi, "default", 30.0),
        snap(ProviderId::Claude, "default", 40.0),
    ];
    let order = vec![
        (ProviderId::Antigravity, "default".to_string()),
        (ProviderId::Kimi, "default".to_string()),
        (ProviderId::Antigravity, "acc-1".to_string()),
    ];
    core::sort_snapshots_by_order(&mut snaps, &order);
    let keys: Vec<(ProviderId, &str)> = snaps
        .iter()
        .map(|s| (s.provider, s.account_id.as_str()))
        .collect();
    assert_eq!(
        keys,
        vec![
            (ProviderId::Antigravity, "default"),
            (ProviderId::Kimi, "default"),
            (ProviderId::Antigravity, "acc-1"),
            (ProviderId::Claude, "default"),
        ]
    );
}

#[test]
fn multi_account_order_preserves_registry_input_order() {
    // Within a provider, display order is the resolved registry order
    // (input order here), NOT label-alphabetical: a labeled default
    // account must not sink below an unlabeled secondary account.
    let mut kimi_b = snap(ProviderId::Kimi, "acc-b", 10.0);
    kimi_b.account_label = Some("zeta".to_string());
    let mut kimi_default = snap(ProviderId::Kimi, "default", 20.0);
    kimi_default.account_label = Some("alpha".to_string());
    let kimi_a = snap(ProviderId::Kimi, "acc-a", 30.0);
    let claude = snap(ProviderId::Claude, "default", 40.0);
    let mut snaps = vec![kimi_b, claude, kimi_default, kimi_a];
    core::sort_snapshots(&mut snaps);
    let order: Vec<(ProviderId, &str)> = snaps
        .iter()
        .map(|s| (s.provider, s.account_id.as_str()))
        .collect();
    assert_eq!(
        order,
        vec![
            (ProviderId::Claude, "default"),
            (ProviderId::Kimi, "acc-b"),
            (ProviderId::Kimi, "default"),
            (ProviderId::Kimi, "acc-a"),
        ]
    );
}
