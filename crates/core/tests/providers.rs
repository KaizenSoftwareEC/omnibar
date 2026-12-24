use core::providers::{
    parse_antigravity_quota, parse_claude_usage, parse_codex_usage, parse_kimi_usage,
};
use core::ProviderId;
use serde_json::json;

const NOW: i64 = 1_700_000_000;

#[test]
fn claude_limits_array_is_preferred_and_percent_units() {
    // Shape from Win-CodexBar scoped_weekly.rs: limits[] {kind, percent, resetsAt}
    let v = json!({
        "limits": [
            {"kind": "session", "percent": 42.0, "resetsAt": "2023-11-14T22:13:20Z"},
            {"kind": "weekly_all", "percent": 63.5, "resetsAt": "2023-11-20T22:13:20Z"}
        ],
        "extra_usage": {"is_enabled": true, "used_credits": 250, "monthly_limit": 1000, "currency": "USD"}
    });
    let snap = parse_claude_usage(&v, Some("Max 20x"), NOW).unwrap();
    assert_eq!(snap.provider, ProviderId::Claude);
    assert_eq!(snap.windows.len(), 2);
    assert_eq!(snap.windows[0].used_percent, 42.0);
    assert_eq!(snap.windows[0].remaining_percent(), 58.0);
    assert!(snap.windows[0].resets_at_unix.is_some());
    assert_eq!(snap.plan.as_deref(), Some("Max 20x"));
    // extra usage balance = monthly_limit - used_credits (minor units -> dollars below)
    assert_eq!(snap.balances.len(), 1);
    assert_eq!(snap.balances[0].currency, "USD");
}

#[test]
fn claude_legacy_fields_used_when_no_limits() {
    let v = json!({
        "five_hour": {"utilization": 10.0, "resets_at": "2023-11-15T00:00:00Z"},
        "seven_day": {"utilization": 90.0, "resets_at": "2023-11-21T00:00:00Z"}
    });
    let snap = parse_claude_usage(&v, None, NOW).unwrap();
    assert_eq!(snap.windows.len(), 2);
    assert_eq!(snap.windows[1].remaining_percent(), 10.0);
}

#[test]
fn codex_wham_windows_balance_and_plan() {
    let v = json!({
        "plan_type": "pro",
        "rate_limit": {
            "primary_window": {"used_percent": 24, "limit_window_seconds": 18000, "reset_at": 1700007200},
            "secondary_window": {"used_percent": 55, "limit_window_seconds": 604800, "reset_at": 1700500000},
            "credits": {"has_credits": true, "unlimited": false, "balance": "3.50"}
        },
        "rate_limit_reset_credits": {"available_count": 2}
    });
    let snap = parse_codex_usage(&v, NOW).unwrap();
    assert_eq!(snap.provider, ProviderId::Codex);
    assert_eq!(snap.plan.as_deref(), Some("pro"));
    assert_eq!(snap.windows.len(), 2);
    assert_eq!(snap.windows[0].label, "window.5h");
    assert_eq!(snap.windows[1].label, "window.7d");
    assert_eq!(snap.balances[0].amount, 3.5);
    assert_eq!(snap.balances[0].currency, "USD");
    assert_eq!(snap.detail.as_deref(), Some("detail.resetCreditsAvailable"));
    assert_eq!(snap.detail_value, Some(2));
}

#[test]
fn kimi_usage_string_numbers_booster_and_total() {
    let v = json!({
        "usage": {"limit": "1000", "used": "250", "remaining": "750", "resetTime": "2023-11-14T22:13:20Z"},
        "totalQuota": {"limit": 10000, "remaining": 8000},
        "boosterWallet": {"status": "ACTIVE", "balance": {"amountLeft": "250000000", "unit": "CNY"}}
    });
    let snap = parse_kimi_usage(&v, NOW).unwrap();
    assert_eq!(snap.provider, ProviderId::Kimi);
    assert!(!snap.windows.is_empty());
    // booster: 250000000 * 1e-8 CNY = 2.5
    assert!(snap
        .balances
        .iter()
        .any(|b| (b.amount - 2.5).abs() < 1e-9 && b.currency == "CNY"));
}

#[test]
fn kimi_usage_missing_used_defaults_to_zero() {
    // Post-reset live shape: the API omits `used` when it is 0
    // (usage.limit present, usage.used absent) — that must parse as
    // a fresh 0%-used window, not "no quota windows" invalidResponse.
    let v = json!({
        "usage": {"limit": 100, "resetTime": 1797194736},
        "limits": [{"window": {"duration": 5, "timeUnit": "HOUR"}, "detail": {"limit": 100}}],
        "booster_wallet": {"status": "ACTIVE", "balance": {"amountLeft": 0}}
    });
    let snap = parse_kimi_usage(&v, NOW).unwrap();
    let usage = snap
        .windows
        .iter()
        .find(|w| w.id == "5h")
        .expect("usage window");
    assert_eq!(usage.used_percent, 0.0);
    assert_eq!(usage.resets_at_unix, Some(1797194736));
}

#[test]
fn kimi_limits_weekly_first_and_not_mislabeled_as_5h() {
    // Root cause of the duplicate \"5 horas\" bars: limits[] windows
    // were stored as limit-{i} with no window_seconds, so the panel
    // fell back for both and the weekly one showed as 5h. The weekly
    // window must carry 604800s / window.7d / id 7d and sort first.
    let v = json!({
        "limits": [
            {"window": {"duration": 5, "timeUnit": "HOUR"}, "detail": {"limit": 100, "used": 10, "resetTime": NOW + 3600}},
            {"window": {"duration": 7, "timeUnit": "DAY"}, "detail": {"limit": 1000, "used": 900, "resetTime": NOW + 6 * 86400}}
        ],
        "usage": {"limit": 100, "used": 10, "resetTime": NOW + 3600},
        "totalQuota": {"limit": 1000, "used": 900, "resetTime": NOW + 6 * 86400}
    });
    let snap = parse_kimi_usage(&v, NOW).unwrap();
    assert_eq!(
        snap.windows.len(),
        2,
        "usage/totalQuota must dedupe against limits[]: {:?}",
        snap.windows
            .iter()
            .map(|w| (&w.id, &w.label))
            .collect::<Vec<_>>()
    );
    assert_eq!(snap.windows[0].id, "7d");
    assert_eq!(snap.windows[0].label, "window.7d");
    assert_eq!(snap.windows[0].window_seconds, Some(604800));
    assert_eq!(snap.windows[1].id, "5h");
    assert_eq!(snap.windows[1].label, "window.5h");
    assert_eq!(snap.windows[1].window_seconds, Some(18000));
}

#[test]
fn kimi_usage_with_weekly_reset_is_7d_not_duplicate_5h() {
    // Live payload shape (history.jsonl evidence): limits[] carries only
    // the 5h window (duration 300, no unit); `usage` is the second
    // window and its reset lands ~6d20h out. Hardcoding usage as 5h
    // produced the duplicate "5 horas" bar; deduping it against the
    // limits 5h window dropped the weekly bar entirely.
    let v = json!({
        "limits": [
            {"window": {"duration": 300}, "detail": {"limit": 100, "used": 10, "resetTime": NOW + 3600}}
        ],
        "usage": {"limit": 1000, "used": 900, "resetTime": NOW + 6 * 86400 + 20 * 3600}
    });
    let snap = parse_kimi_usage(&v, NOW).unwrap();
    assert_eq!(snap.windows.len(), 2);
    assert_eq!(snap.windows[0].id, "7d");
    assert_eq!(snap.windows[0].label, "window.7d");
    assert_eq!(snap.windows[0].window_seconds, Some(604800));
    assert!((snap.windows[0].used_percent - 90.0).abs() < 1e-9);
    assert_eq!(snap.windows[1].id, "5h");
    assert_eq!(snap.windows[1].label, "window.5h");
    assert_eq!(snap.windows[1].window_seconds, Some(18000));
}

#[test]
fn kimi_usages_new_plan_monthly_and_5h_ignores_legacy_fields() {
    let v = json!({
        "user": {"membership": {"level": "LEVEL_PLUS"}},
        "usages": {
            "limit_5h": {"used_ratio": 0.0032, "reset_time": NOW + 10_800},
            "limit_month_total": {"used_ratio": 0.0009, "reset_time": NOW + 20 * 86_400},
            "limit_month_code": {"used_ratio": 0.0008, "reset_time": NOW + 20 * 86_400}
        },
        "limits": [
            {"window": {"duration": 300}, "detail": {"limit": "100", "remaining": "100"}}
        ],
        "usage": {"limit": "100", "remaining": "100", "resetTime": NOW + 6 * 86_400},
        "boosterWallet": {"status": "ACTIVE", "balance": {"amountLeft": "250000000", "unit": "CNY"}}
    });
    let snap = parse_kimi_usage(&v, NOW).unwrap();
    assert_eq!(snap.plan.as_deref(), Some("LEVEL_PLUS"));
    assert_eq!(snap.windows.len(), 2);
    assert_eq!(snap.windows[0].id, "monthly");
    assert_eq!(snap.windows[0].label, "window.monthly");
    assert_eq!(snap.windows[0].window_seconds, Some(2_592_000));
    assert!((snap.windows[0].used_percent - 0.09).abs() < 1e-9);
    assert_eq!(snap.windows[0].resets_at_unix, Some(NOW + 20 * 86_400));
    assert_eq!(snap.windows[1].id, "5h");
    assert_eq!(snap.windows[1].label, "window.5h");
    assert_eq!(snap.windows[1].window_seconds, Some(18_000));
    assert!((snap.windows[1].used_percent - 0.32).abs() < 1e-9);
    assert_eq!(snap.windows[1].resets_at_unix, Some(NOW + 10_800));
    assert!(snap
        .balances
        .iter()
        .any(|b| (b.amount - 2.5).abs() < 1e-9 && b.currency == "CNY"));
}

#[test]
fn kimi_usages_legacy_plan_includes_7d_when_present() {
    let v = json!({
        "usages": {
            "limit_5h": {"used_ratio": 0.1, "reset_time": NOW + 3_600},
            "limit_7d": {"used_ratio": "0.45", "reset_time": NOW + 5 * 86_400},
            "limit_month_total": {"used_ratio": 0.2, "reset_time": NOW + 25 * 86_400}
        }
    });
    let snap = parse_kimi_usage(&v, NOW).unwrap();
    assert_eq!(snap.windows.len(), 3);
    assert_eq!(snap.windows[0].id, "monthly");
    assert_eq!(snap.windows[0].window_seconds, Some(2_592_000));
    assert!((snap.windows[0].used_percent - 20.0).abs() < 1e-9);
    assert_eq!(snap.windows[1].id, "7d");
    assert_eq!(snap.windows[1].window_seconds, Some(604_800));
    assert!((snap.windows[1].used_percent - 45.0).abs() < 1e-9);
    assert_eq!(snap.windows[2].id, "5h");
    assert_eq!(snap.windows[2].window_seconds, Some(18_000));
    assert!((snap.windows[2].used_percent - 10.0).abs() < 1e-9);
}

#[test]
fn kimi_usages_post_reset_omitted_ratio_and_month_code_fallback() {
    let v = json!({
        "usages": {
            "limit_5h": {"reset_time": NOW + 18_000},
            "limit_7d": {},
            "limit_month_code": {"used_ratio": 0.12, "reset_time": NOW + 28 * 86_400}
        }
    });
    let snap = parse_kimi_usage(&v, NOW).unwrap();
    assert_eq!(snap.windows.len(), 2);
    assert_eq!(snap.windows[0].id, "monthly");
    assert_eq!(snap.windows[0].label, "window.monthly");
    assert_eq!(snap.windows[0].window_seconds, Some(2_592_000));
    assert!((snap.windows[0].used_percent - 12.0).abs() < 1e-9);
    assert_eq!(snap.windows[1].id, "5h");
    assert_eq!(snap.windows[1].used_percent, 0.0);
    assert_eq!(snap.windows[1].resets_at_unix, Some(NOW + 18_000));
}

#[test]
fn antigravity_groups_remaining_fraction() {
    let v = json!({
        "groups": [
            {"displayName": "Gemini", "buckets": [
                {"bucketId": "session", "displayName": "5 hour", "remainingFraction": 0.66, "resetTime": "2023-11-14T22:13:20Z"},
                {"bucketId": "weekly", "displayName": "7 day", "remaining": {"case": "fraction", "value": 0.25}, "resetTime": 1700007200}
            ]},
            {"displayName": "Disabled group", "buckets": [
                {"bucketId": "x", "displayName": "Off", "remainingFraction": 0.5, "disabled": true}
            ]}
        ]
    });
    let snap = parse_antigravity_quota(&v, Some("Google AI Pro"), NOW).unwrap();
    assert_eq!(snap.provider, ProviderId::Antigravity);
    assert_eq!(snap.windows.len(), 2);
    assert!((snap.windows[0].used_percent - 34.0).abs() < 1e-6);
    assert!((snap.windows[1].used_percent - 75.0).abs() < 1e-6);
    assert_eq!(snap.plan.as_deref(), Some("Google AI Pro"));
    assert_eq!(snap.windows[0].label, "window.geminiFiveHour");
    assert_eq!(snap.windows[1].label, "window.geminiWeekly");
}

#[test]
fn antigravity_real_groups_map_to_model_labels() {
    // Live shape: both weekly buckets share displayName "Weekly Limit
    // Remaining"; the group name is what distinguishes Gemini from
    // Claude/GPT, so labels must come from group + bucket kind.
    let v = json!({
        "groups": [
            {"displayName": "Gemini Models", "buckets": [
                {"bucketId": "gemini-weekly", "displayName": "Weekly Limit Remaining", "remainingFraction": 1.0, "resetTime": 1797717091},
                {"bucketId": "gemini-5h", "displayName": "Five Hour Limit Remaining", "remainingFraction": 1.0, "resetTime": 1797145990}
            ]},
            {"displayName": "Claude and GPT models", "buckets": [
                {"bucketId": "3p-weekly", "displayName": "Weekly Limit Remaining", "remainingFraction": 0.0, "resetTime": 1797284783}
            ]}
        ]
    });
    let snap = parse_antigravity_quota(&v, None, NOW).unwrap();
    assert_eq!(snap.windows.len(), 3);
    assert_eq!(snap.windows[0].label, "window.geminiWeekly");
    assert_eq!(snap.windows[1].label, "window.geminiFiveHour");
    assert_eq!(snap.windows[2].label, "window.claudeWeekly");
    // ids keep the group prefix (history/pace keying unchanged).
    assert_eq!(snap.windows[2].id, "Claude and GPT models:3p-weekly");
    assert!((snap.windows[2].used_percent - 100.0).abs() < 1e-6);
    // Window durations let the detail daily chart pick weekly over 5h.
    assert_eq!(snap.windows[0].window_seconds, Some(7 * 86_400));
    assert_eq!(snap.windows[1].window_seconds, Some(5 * 3_600));
    assert_eq!(snap.windows[2].window_seconds, Some(7 * 86_400));
}

#[test]
fn malformed_payloads_error_instead_of_panicking() {
    assert!(parse_claude_usage(&json!({"nope": 1}), None, NOW).is_err());
    assert!(parse_codex_usage(&json!({}), NOW).is_err());
    assert!(parse_kimi_usage(&json!({"usage": {}}), NOW).is_err());
    assert!(parse_antigravity_quota(&json!({"groups": []}), None, NOW).is_err());
}
