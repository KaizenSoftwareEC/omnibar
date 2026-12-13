use core::alerts::{
    classify_window, evaluate_credential, AlertConfig, AlertEvent, AlertState,
    ProviderThresholdMode, WindowKind,
};
use core::{ProviderId, ProviderSnapshot, QuotaWindow, SnapshotStatus};

const NOW: i64 = 1_700_000_000;

fn window(id: &str, used_percent: f64) -> QuotaWindow {
    QuotaWindow {
        id: id.into(),
        label: id.into(),
        used_percent,
        resets_at_unix: None,
        window_seconds: None,
    }
}

fn snap(provider: ProviderId, windows: Vec<QuotaWindow>) -> ProviderSnapshot {
    ProviderSnapshot {
        provider,
        account_id: "default".to_string(),
        account_label: None,
        auth_method: None,
        plan: None,
        windows,
        balances: vec![],
        status: SnapshotStatus::Ok,
        fetched_at_unix: NOW,
        stale: false,
        detail: None,
        detail_value: None,
    }
}

fn cfg() -> AlertConfig {
    AlertConfig::default()
}

#[test]
fn breach_fires_once_edge_triggered() {
    let mut state = AlertState::default();
    let snaps = vec![snap(ProviderId::Claude, vec![window("5h", 85.0)])]; // 15% left < 20
    let events = state.evaluate(&snaps, &cfg(), NOW);
    assert_eq!(events.len(), 1);
    assert!(matches!(
        events[0],
        AlertEvent::ThresholdBreach {
            provider: ProviderId::Claude,
            ..
        }
    ));
    assert!(state.any_breached());
    // Same data again: no re-fire.
    assert!(state.evaluate(&snaps, &cfg(), NOW).is_empty());
}

#[test]
fn restore_fires_when_back_above_threshold() {
    let mut state = AlertState::default();
    let low = vec![snap(ProviderId::Codex, vec![window("primary", 90.0)])];
    assert_eq!(state.evaluate(&low, &cfg(), NOW).len(), 1);
    let high = vec![snap(ProviderId::Codex, vec![window("primary", 50.0)])];
    let events = state.evaluate(&high, &cfg(), NOW);
    assert_eq!(events.len(), 1);
    assert!(matches!(events[0], AlertEvent::Restored { .. }));
    assert!(!state.any_breached());
    assert!(state.evaluate(&high, &cfg(), NOW).is_empty());
}

#[test]
fn exhausted_fires_instead_of_breach_and_restores() {
    let mut state = AlertState::default();
    let dead = vec![snap(ProviderId::Kimi, vec![window("5h", 100.0)])];
    let events = state.evaluate(&dead, &cfg(), NOW);
    assert_eq!(events.len(), 1);
    assert!(matches!(events[0], AlertEvent::Exhausted { .. }));
    assert!(state.any_breached());
    // Exhausted -> still breached but not exhausted: no event, still alert state.
    let low = vec![snap(ProviderId::Kimi, vec![window("5h", 95.0)])];
    assert!(state.evaluate(&low, &cfg(), NOW).is_empty());
    assert!(state.any_breached());
    // -> healthy: Restored exactly once.
    let high = vec![snap(ProviderId::Kimi, vec![window("5h", 10.0)])];
    let events = state.evaluate(&high, &cfg(), NOW);
    assert_eq!(events.len(), 1);
    assert!(matches!(events[0], AlertEvent::Restored { .. }));
}

#[test]
fn stale_or_non_ok_snapshots_never_fire_and_clear_state() {
    let mut state = AlertState::default();
    let low = vec![snap(ProviderId::Claude, vec![window("5h", 90.0)])];
    assert_eq!(state.evaluate(&low, &cfg(), NOW).len(), 1);
    assert!(state.any_breached());

    let mut stale = snap(ProviderId::Claude, vec![window("5h", 90.0)]);
    stale.stale = true;
    assert!(state.evaluate(&[stale], &cfg(), NOW).is_empty());
    assert!(!state.any_breached());

    let mut expired = snap(ProviderId::Claude, vec![window("5h", 90.0)]);
    expired.status = SnapshotStatus::AuthExpired;
    assert!(state.evaluate(&[expired], &cfg(), NOW).is_empty());

    // Fresh low data breaches again after the cleared state.
    assert_eq!(state.evaluate(&low, &cfg(), NOW).len(), 1);
}

#[test]
fn provider_off_suppresses_and_custom_changes_threshold() {
    let snaps = vec![snap(ProviderId::Claude, vec![window("5h", 95.0)])]; // 5% left

    let mut off = AlertState::default();
    let mut c = cfg();
    c.per_provider
        .insert(ProviderId::Claude, ProviderThresholdMode::Off);
    assert!(off.evaluate(&snaps, &c, NOW).is_empty());
    assert!(!off.any_breached());

    let mut custom = AlertState::default();
    let mut c = cfg();
    c.per_provider
        .insert(ProviderId::Claude, ProviderThresholdMode::Custom(3.0));
    assert!(custom.evaluate(&snaps, &c, NOW).is_empty()); // 5% left is above 3%

    let mut c = cfg();
    c.per_provider
        .insert(ProviderId::Claude, ProviderThresholdMode::Custom(50.0));
    let snaps40 = vec![snap(ProviderId::Claude, vec![window("5h", 60.0)])]; // 40% left
    assert_eq!(custom.evaluate(&snaps40, &c, NOW).len(), 1);
}

#[test]
fn per_window_override_beats_provider_custom() {
    let mut config = cfg();
    config.session_threshold_percent = Some(30.0);
    config
        .per_provider
        .insert(ProviderId::Claude, ProviderThresholdMode::Custom(10.0));
    // 20% left: session window breaches its 30% override, weekly does not breach custom 10%.
    let snaps = vec![snap(
        ProviderId::Claude,
        vec![window("5h", 80.0), window("7d", 80.0)],
    )];
    let mut state = AlertState::default();
    let events = state.evaluate(&snaps, &config, NOW);
    assert_eq!(events.len(), 1);
    assert!(matches!(
        events[0],
        AlertEvent::ThresholdBreach { ref window_id, .. } if window_id == "5h"
    ));
}

#[test]
fn window_kind_classification() {
    assert_eq!(classify_window("5h", None), WindowKind::Session);
    assert_eq!(classify_window("7d", None), WindowKind::Weekly);
    assert_eq!(
        classify_window("primary", Some(18_000)),
        WindowKind::Session
    );
    assert_eq!(
        classify_window("secondary", Some(604_800)),
        WindowKind::Weekly
    );
    assert_eq!(classify_window("monthly", None), WindowKind::Other);
    assert_eq!(
        classify_window("antigravity-week-bucket", None),
        WindowKind::Weekly
    );
    assert_eq!(
        classify_window("antigravity-session-bucket", None),
        WindowKind::Session
    );
    assert_eq!(classify_window("arr-0", Some(604_800)), WindowKind::Weekly);
}

#[test]
fn reset_soon_fires_once_per_reset_time() {
    let mut state = AlertState::default();
    let mut w = window("5h", 10.0);
    w.resets_at_unix = Some(NOW + 600); // 10 min away, default window is 15 min
    let snaps = vec![snap(ProviderId::Claude, vec![w])];
    let events = state.evaluate(&snaps, &cfg(), NOW);
    assert_eq!(events.len(), 1);
    assert!(matches!(
        events[0],
        AlertEvent::ResetSoon {
            provider: ProviderId::Claude,
            ..
        }
    ));
    assert!(state.evaluate(&snaps, &cfg(), NOW).is_empty());

    // A later reset time within the window is a new reset cycle: fires again.
    let mut w2 = window("5h", 10.0);
    w2.resets_at_unix = Some(NOW + 900);
    let snaps2 = vec![snap(ProviderId::Claude, vec![w2])];
    assert_eq!(state.evaluate(&snaps2, &cfg(), NOW + 300).len(), 1);

    // Reset far in the future: no warning.
    let mut w3 = window("5h", 10.0);
    w3.resets_at_unix = Some(NOW + 86_400);
    let snaps3 = vec![snap(ProviderId::Claude, vec![w3])];
    assert!(state.evaluate(&snaps3, &cfg(), NOW).is_empty());
}

#[test]
fn credential_expiring_fires_once_per_expiry_value() {
    let mut state = AlertState::default();
    let week = 7 * 86_400;
    // Pasted keys have no expiry: never fires.
    assert!(
        evaluate_credential(&mut state, ProviderId::Codex, "default", None, NOW, week).is_empty()
    );
    // Expiry in 3 days: fires once.
    let exp = NOW + 3 * 86_400;
    let events = evaluate_credential(
        &mut state,
        ProviderId::Codex,
        "default",
        Some(exp),
        NOW,
        week,
    );
    assert_eq!(events.len(), 1);
    assert!(matches!(
        events[0],
        AlertEvent::CredentialExpiring {
            provider: ProviderId::Codex,
            ..
        }
    ));
    assert!(evaluate_credential(
        &mut state,
        ProviderId::Codex,
        "default",
        Some(exp),
        NOW + 3600,
        week
    )
    .is_empty());
    // Token rotated (new expiry): fires again for the new value.
    let exp2 = NOW + 6 * 86_400;
    assert_eq!(
        evaluate_credential(
            &mut state,
            ProviderId::Codex,
            "default",
            Some(exp2),
            NOW,
            week
        )
        .len(),
        1
    );
    // Expiry far away or already past: no warning.
    assert!(evaluate_credential(
        &mut state,
        ProviderId::Claude,
        "default",
        Some(NOW + 30 * 86_400),
        NOW,
        week
    )
    .is_empty());
    assert!(evaluate_credential(
        &mut state,
        ProviderId::Kimi,
        "default",
        Some(NOW - 10),
        NOW,
        week
    )
    .is_empty());
}

#[test]
fn is_critical_behavior_unchanged() {
    // Existing behavior pinned: alerts must not change is_critical semantics.
    let s = snap(ProviderId::Claude, vec![window("5h", 85.0)]); // 15% left
    assert!(s.is_critical(20.0));
    assert!(!s.is_critical(10.0));
    let mut stale = snap(ProviderId::Claude, vec![window("5h", 85.0)]);
    stale.stale = true;
    // is_critical ignores stale today; the alert engine gates on stale instead.
    assert!(stale.is_critical(20.0));
}

#[test]
fn monthly_window_with_seconds_is_not_weekly() {
    // S2 (§6 minimal): a monthly/tertiary window reporting window_seconds
    // (e.g. Codex array form at 30d) must classify Other, not Weekly.
    use core::alerts::{classify_window, WindowKind};
    assert_eq!(classify_window("arr-2", Some(2_592_000)), WindowKind::Other);
    assert_eq!(
        classify_window("monthly", Some(2_592_000)),
        WindowKind::Other
    );
    assert_eq!(classify_window("5h", Some(18_000)), WindowKind::Session);
    assert_eq!(classify_window("7d", Some(604_800)), WindowKind::Weekly);
    assert_eq!(classify_window("w", Some(13 * 86_400)), WindowKind::Weekly);
    assert_eq!(classify_window("w", Some(14 * 86_400)), WindowKind::Other);
}

#[test]
fn provider_off_silences_exhausted() {
    // S3/S5 (verifier probe): Off must silence every alert for the provider,
    // including exhaustion at 0% remaining — and must not drive the tray red.
    let mut c = cfg();
    c.per_provider
        .insert(ProviderId::Claude, ProviderThresholdMode::Off);
    let mut s = AlertState::default();
    let ev = s.evaluate(
        &[snap(ProviderId::Claude, vec![window("5h", 100.0)])],
        &c,
        NOW,
    );
    assert!(ev.is_empty(), "Off fired {ev:?}");
    assert!(!s.any_breached());
}

#[test]
fn provider_off_silences_reset_soon() {
    // S3/S4 (verifier probe): Off also silences reset-soon warnings.
    let mut c = cfg();
    c.per_provider
        .insert(ProviderId::Claude, ProviderThresholdMode::Off);
    let mut w = window("5h", 10.0);
    w.resets_at_unix = Some(NOW + 600);
    let mut s = AlertState::default();
    assert!(s
        .evaluate(&[snap(ProviderId::Claude, vec![w])], &c, NOW)
        .is_empty());
}

#[test]
fn remaining_exactly_at_threshold_does_not_breach() {
    // S8 (verifier probe): breach is strict `< threshold`, like is_critical.
    let mut s = AlertState::default();
    assert!(s
        .evaluate(
            &[snap(ProviderId::Claude, vec![window("5h", 80.0)])],
            &cfg(),
            NOW
        )
        .is_empty());
}

#[test]
fn stored_credential_surfaces_absolute_expiry() {
    use core::auth::parse_stored_secret;
    // New-format vault JSON carries the absolute expiry stamped at store time.
    let json = r#"{"access_token":"a","refresh_token":"r","expires_at_unix":1700604800}"#;
    let cred = parse_stored_secret(json);
    assert_eq!(cred.access_token, "a");
    assert_eq!(cred.expires_at_unix, Some(1_700_604_800));

    // Legacy vault JSON (only a relative expires_in) cannot derive an
    // absolute expiry — stays None instead of guessing.
    let legacy = r#"{"access_token":"a","expires_in_secs":3600}"#;
    assert_eq!(parse_stored_secret(legacy).expires_at_unix, None);

    // Pasted raw keys never expire.
    assert_eq!(parse_stored_secret("sk-pasted").expires_at_unix, None);
}

fn pace_report(
    state: core::pace::PaceState,
    projected: Option<i64>,
    lasts: Option<bool>,
    resets: Option<i64>,
) -> core::pace::PaceReport {
    core::pace::PaceReport {
        provider: ProviderId::Claude,
        account_id: "default".to_string(),
        window_id: "5h".into(),
        remaining_percent: 10.0,
        pace_percent: Some(-15.0),
        state,
        burn_rate_per_hour: Some(15.0),
        projected_exhaustion_unix: projected,
        lasts_until_reset: lasts,
        daily_target_percent: None,
        resets_at_unix: resets,
    }
}

#[test]
fn pace_alert_fires_once_per_reset_cycle() {
    use core::pace::PaceState;
    let mut state = AlertState::default();
    let now = NOW;
    let behind = pace_report(
        PaceState::Behind,
        Some(now + 1200),
        Some(false),
        Some(now + 3600),
    );
    let events = state.evaluate_pace(std::slice::from_ref(&behind));
    assert_eq!(events.len(), 1);
    assert!(matches!(
        events[0],
        AlertEvent::PaceRunningOut {
            provider: ProviderId::Claude,
            ..
        }
    ));
    // Same cycle again: silent.
    assert!(state
        .evaluate_pace(std::slice::from_ref(&behind))
        .is_empty());
    // Next reset cycle (new resets_at): fires again.
    let next = core::pace::PaceReport {
        resets_at_unix: Some(now + 3600 + 18_000),
        projected_exhaustion_unix: Some(now + 3600 + 17_000),
        ..behind
    };
    assert_eq!(state.evaluate_pace(&[next]).len(), 1);
}

#[test]
fn pace_alert_silent_when_lasting_or_not_behind() {
    use core::pace::PaceState;
    let mut state = AlertState::default();
    // Behind by pace band but projection reaches the reset: silent.
    let lasts = pace_report(
        PaceState::Behind,
        Some(NOW + 7200),
        Some(true),
        Some(NOW + 3600),
    );
    assert!(state.evaluate_pace(&[lasts]).is_empty());
    // Ahead/on-track never fire, even with a projection timestamp present.
    let ahead = pace_report(
        PaceState::Ahead,
        Some(NOW + 1200),
        Some(true),
        Some(NOW + 3600),
    );
    assert!(state.evaluate_pace(&[ahead]).is_empty());
    let ontrack = pace_report(PaceState::OnTrack, None, None, Some(NOW + 3600));
    assert!(state.evaluate_pace(&[ontrack]).is_empty());
}

#[test]
fn pace_alert_same_resets_new_projection_stays_silent() {
    let mut state = AlertState::default();
    let a = pace_report(
        core::pace::PaceState::Behind,
        Some(NOW + 1200),
        Some(false),
        Some(NOW + 3600),
    );
    assert_eq!(state.evaluate_pace(std::slice::from_ref(&a)).len(), 1);
    let b = pace_report(
        core::pace::PaceState::Behind,
        Some(NOW + 600),
        Some(false),
        Some(NOW + 3600),
    );
    assert!(state.evaluate_pace(std::slice::from_ref(&b)).is_empty());
}

#[test]
fn pace_alert_silent_when_exhausted() {
    // Exhaustion already alerts via the Exhausted event; the pace alert
    // must not duplicate it in the same cycle.
    let mut state = AlertState::default();
    let exhausted = pace_report(
        core::pace::PaceState::Exhausted,
        Some(NOW),
        Some(false),
        Some(NOW + 3600),
    );
    assert!(state
        .evaluate_pace(std::slice::from_ref(&exhausted))
        .is_empty());
}

#[test]
fn pace_alert_without_reset_refires_when_projection_advances() {
    // No resets_at: dedup key is the moving projection, so each advanced
    // projection is a new alert (pinned current semantics).
    let mut state = AlertState::default();
    let a = pace_report(
        core::pace::PaceState::Behind,
        Some(NOW + 1200),
        Some(false),
        None,
    );
    assert_eq!(state.evaluate_pace(std::slice::from_ref(&a)).len(), 1);
    let b = pace_report(
        core::pace::PaceState::Behind,
        Some(NOW + 600),
        Some(false),
        None,
    );
    assert_eq!(state.evaluate_pace(std::slice::from_ref(&b)).len(), 1);
    // Same projection again: silent.
    assert!(state.evaluate_pace(std::slice::from_ref(&b)).is_empty());
}

#[test]
fn pace_alert_refires_after_window_absent_one_evaluation() {
    // pace_warned retains only windows present in the latest call: a
    // transient absence clears the dedup, so the same cycle refires on
    // return (pinned current semantics, mirrors the windows retain).
    let mut state = AlertState::default();
    let a = pace_report(
        core::pace::PaceState::Behind,
        Some(NOW + 1200),
        Some(false),
        Some(NOW + 3600),
    );
    assert_eq!(state.evaluate_pace(std::slice::from_ref(&a)).len(), 1);
    assert!(state.evaluate_pace(&[]).is_empty());
    assert_eq!(state.evaluate_pace(std::slice::from_ref(&a)).len(), 1);
}
