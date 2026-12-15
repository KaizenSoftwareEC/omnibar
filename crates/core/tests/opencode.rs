use core::connectors::opencode::{
    build_local_snapshot, build_token_aggregates, fallback_free_reset_unix, opencode_model_shares,
    parse_failed_free_sessions, parse_free_limit_from_messages, parse_usage_limits,
    parse_usage_stats, parse_wsl_db_probe_json, parse_wsl_distro_list, OpenCodeEnvironment,
    OpenCodeFreeLimit, OpenCodeLocalData,
};
use core::{ProviderId, SnapshotStatus};

fn utf16le_bytes(text: &str, bom: bool) -> Vec<u8> {
    let mut out = Vec::new();
    if bom {
        out.extend_from_slice(&[0xFF, 0xFE]);
    }
    for u in text.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

#[test]
fn wsl_distro_list_decodes_utf16le_and_skips_empty_and_docker() {
    let raw = utf16le_bytes(
        "Ubuntu\r\ndocker-desktop\r\n\r\ndocker-desktop-data\r\nDebian\r\n",
        true,
    );
    assert_eq!(parse_wsl_distro_list(&raw), vec!["Ubuntu", "Debian"]);

    let mut no_bom = utf16le_bytes("openSUSE-Tumbleweed\r\nUbuntu\r\n", false);
    no_bom.push(0);
    assert_eq!(
        parse_wsl_distro_list(&no_bom),
        vec!["openSUSE-Tumbleweed", "Ubuntu"]
    );
    assert!(parse_wsl_distro_list(&[]).is_empty());
    assert!(parse_wsl_distro_list(&[0xFF]).is_empty());
}

#[test]
fn environment_ids_roundtrip() {
    assert_eq!(OpenCodeEnvironment::Windows.id(), "windows");
    assert_eq!(OpenCodeEnvironment::Windows.display_label(), "Windows");
    let wsl = OpenCodeEnvironment::Wsl("Ubuntu".into());
    assert_eq!(wsl.id(), "wsl:Ubuntu");
    assert_eq!(wsl.display_label(), "WSL · Ubuntu");
    assert_eq!(OpenCodeEnvironment::from_id("wsl:Ubuntu"), Some(wsl));
    assert_eq!(
        OpenCodeEnvironment::from_id("windows"),
        Some(OpenCodeEnvironment::Windows)
    );
    assert_eq!(OpenCodeEnvironment::from_id("wsl:"), None);
    assert_eq!(OpenCodeEnvironment::from_id("macos"), None);
}

#[test]
fn usage_limits_parses_null_go_meters_and_console_budgets() {
    assert_eq!(
        parse_usage_limits(r#"{"location":{"directory":"/home/hitsu"},"data":null}"#).unwrap(),
        None
    );
    assert!(parse_usage_limits("{bad").is_err());
    assert!(parse_usage_limits(r#"{"location":{}}"#).is_err());

    let json = r#"{
      "location": {"directory": "/home/hitsu"},
      "data": {
        "workspace": {"id": "ws_1", "name": "Team Go", "usageURL": "https://opencode.ai/console/go"},
        "go": {
          "rolling": {"percent": 12.5, "limited": false, "resetsAt": 1761735358000},
          "weekly": {"percent": 85.0, "limited": true, "resetsAt": 1762000000000},
          "monthly": {"percent": 30.0, "limited": false, "resetsAt": 1764000000000}
        },
        "budgets": [
          {
            "id": "b1", "limit": 50.0, "spent": 12.5, "scope": "combined", "per": "set",
            "coverage": "all", "models": [], "vendors": [], "picked": true, "shared": false,
            "resetsAt": 1761735358000
          }
        ]
      }
    }"#;
    let limits = parse_usage_limits(json).unwrap().expect("signed in");
    assert_eq!(limits.workspace_name.as_deref(), Some("Team Go"));
    let go = limits.go.expect("go meters");
    assert_eq!(go.rolling.used_percent, 12.5);
    assert_eq!(go.rolling.resets_at_unix, Some(1_761_735_358));
    // `limited: true` means the meter is currently blocking usage.
    assert_eq!(go.weekly.used_percent, 100.0);
    assert_eq!(limits.budgets.len(), 1);
    assert_eq!(limits.budgets[0].limit_usd, 50.0);
    assert_eq!(limits.budgets[0].spent_usd, 12.5);
}

#[test]
fn usage_stats_parses_real_v2_shape() {
    let json = r#"{
      "range": {"from": 1, "to": 2},
      "sessions": 32, "subagents": 4, "prompts": 989, "steps": 10000,
      "tokens": {"input": 1953897, "output": 143961, "reasoning": 239235, "cache": {"read": 60511015, "write": 12}},
      "cost": 1.75,
      "activeDays": 5, "streak": 2,
      "activity": [], "tools": {"mode": "all", "totals": {}, "usage": []},
      "models": [
        {
          "model": {"id": "kimi-for-coding", "providerID": "kimi-code-plan-global", "variant": "max"},
          "steps": 288,
          "tokens": {"input": 1953897, "output": 143961, "reasoning": 239235, "cache": {"read": 60511015, "write": 0}},
          "cost": 1.75
        }
      ]
    }"#;
    let stats = parse_usage_stats(json).unwrap();
    assert_eq!(stats.sessions, 32);
    assert_eq!(stats.prompts, 989);
    assert_eq!(
        stats.total_tokens(),
        1_953_897 + 143_961 + 239_235 + 60_511_015 + 12
    );
    assert_eq!(stats.cost_usd, 1.75);
    assert_eq!(stats.models.len(), 1);
    assert_eq!(stats.models[0].provider_id, "kimi-code-plan-global");
    assert_eq!(stats.models[0].model_id, "kimi-for-coding");
    assert_eq!(stats.models[0].variant.as_deref(), Some("max"));
    assert!(parse_usage_stats("[]").is_err());
}

#[test]
fn build_local_snapshot_maps_go_budgets_and_honest_stats_only_state() {
    let limits = parse_usage_limits(
        r#"{
          "location": {"directory": "/w"},
          "data": {
            "workspace": {"id": "ws_1", "name": "Team Go", "usageURL": "https://opencode.ai/console/go"},
            "go": {
              "rolling": {"percent": 10.0, "limited": false, "resetsAt": 1761735358000},
              "weekly": {"percent": 40.0, "limited": false, "resetsAt": 1762000000000},
              "monthly": {"percent": 20.0, "limited": false, "resetsAt": 1764000000000}
            },
            "budgets": [{"id":"b1","limit":50.0,"spent":12.5,"scope":"combined","per":"set","coverage":"all","models":[],"vendors":[],"picked":true,"shared":false,"resetsAt":1761735358000}]
          }
        }"#,
    )
    .unwrap();
    let today = parse_usage_stats(
        r#"{"sessions":2,"prompts":10,"tokens":{"input":1000,"output":200,"reasoning":0,"cache":{"read":3000,"write":0}},"cost":0.25,"models":[{"model":{"id":"muse-ember-1.1-free","providerID":"opencode"},"steps":1,"tokens":{"input":1000,"output":200,"reasoning":0,"cache":{"read":3000,"write":0}},"cost":0.25}]}"#,
    )
    .unwrap();
    let week = parse_usage_stats(
        r#"{"sessions":9,"prompts":50,"tokens":{"input":5000,"output":1000,"reasoning":500,"cache":{"read":15000,"write":0}},"cost":1.5,"models":[{"model":{"id":"muse-ember-1.1-free","providerID":"opencode"},"steps":2,"tokens":{"input":5000,"output":1000,"reasoning":500,"cache":{"read":15000,"write":0}},"cost":1.5}]}"#,
    )
    .unwrap();
    let data = OpenCodeLocalData {
        limits,
        today,
        week,
        free_limit: None,
        free_prompts_today: Some(4),
        free_prompts_week: Some(40),
    };
    let snap = build_local_snapshot("acc-1", Some("OpenCode · WSL".into()), &data, 1_761_000_000);
    assert_eq!(snap.provider, ProviderId::OpenCode);
    assert_eq!(snap.status, SnapshotStatus::Ok);
    assert_eq!(snap.plan.as_deref(), Some("Team Go"));
    assert_eq!(snap.auth_method.as_deref(), Some("local"));
    assert_eq!(snap.detail, None);
    let ids: Vec<&str> = snap.windows.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(ids, vec!["5h", "7d", "monthly", "budget:b1"]);
    assert_eq!(snap.windows[0].window_seconds, Some(5 * 3600));
    assert_eq!(snap.windows[1].window_seconds, Some(7 * 86_400));
    assert_eq!(snap.windows[2].window_seconds, Some(30 * 86_400));
    assert_eq!(snap.windows[3].used_percent, 25.0);
    assert!(snap
        .balances
        .iter()
        .any(|b| b.label == "balance.consoleBudget" && (b.amount - 37.5).abs() < 1e-9));
    assert!(snap
        .balances
        .iter()
        .any(|b| b.label == "balance.openCodeTokensToday" && b.amount == 4200.0));

    // Signed out of Console: zero fabricated quota bars, zero third-party
    // totals, remaining quota explicitly reported as unavailable.
    let signed_out = OpenCodeLocalData {
        limits: None,
        today: data.today.clone(),
        week: data.week.clone(),
        free_limit: None,
        free_prompts_today: Some(3),
        free_prompts_week: Some(40),
    };
    let snap = build_local_snapshot("acc-1", None, &signed_out, 1_761_000_000);
    assert_eq!(snap.status, SnapshotStatus::Ok);
    assert!(snap.windows.is_empty());
    assert_eq!(
        snap.detail.as_deref(),
        Some("detail.openCodeFreeQuotaUnavailable")
    );
    assert!(snap
        .balances
        .iter()
        .all(|b| b.label != "balance.openCodeTokensToday" && b.label != "balance.openCodeCost7d"));
    assert!(snap
        .balances
        .iter()
        .any(|b| b.label == "balance.openCodePromptsToday" && b.amount == 3.0));
}

#[test]
fn build_local_snapshot_separates_free_lane_consumption_and_prompts() {
    let today = parse_usage_stats(
        r#"{
          "sessions": 3, "prompts": 12,
          "tokens": {"input": 100, "output": 50, "reasoning": 0, "cache": {"read": 0, "write": 0}},
          "cost": 0,
          "models": [
            {"model":{"id":"muse-ember-1.1-free","providerID":"opencode","variant":"high"},"steps":6,"tokens":{"input":42689,"output":1776,"reasoning":3942,"cache":{"read":10000,"write":0}},"cost":0},
            {"model":{"id":"kimi-for-coding","providerID":"kimi-code-plan-global","variant":"max"},"steps":4,"tokens":{"input":500,"output":100,"reasoning":0,"cache":{"read":0,"write":0}},"cost":0}
          ]
        }"#,
    )
    .unwrap();
    let week = parse_usage_stats(
        r#"{
          "sessions": 9, "prompts": 40,
          "tokens": {"input": 0, "output": 0, "reasoning": 0, "cache": {"read": 0, "write": 0}},
          "cost": 0,
          "models": [
            {"model":{"id":"big-pickle","providerID":"opencode"},"steps":2,"tokens":{"input":1000,"output":500,"reasoning":0,"cache":{"read":0,"write":0}},"cost":0},
            {"model":{"id":"flint-v1.1-free","providerID":"opencode","variant":"default"},"steps":3,"tokens":{"input":2000,"output":500,"reasoning":0,"cache":{"read":0,"write":0}},"cost":0},
            {"model":{"id":"gpt-6.3-astra","providerID":"opencode"},"steps":1,"tokens":{"input":9999,"output":1,"reasoning":0,"cache":{"read":0,"write":0}},"cost":2.5}
          ]
        }"#,
    )
    .unwrap();
    let data = OpenCodeLocalData {
        limits: None,
        today,
        week,
        free_limit: Some(OpenCodeFreeLimit {
            resets_at_unix: 1_761_000_600,
        }),
        free_prompts_today: Some(5),
        free_prompts_week: Some(30),
    };
    let snap = build_local_snapshot("acc-1", None, &data, 1_761_000_000);
    let amount_of = |key: &str| {
        snap.balances
            .iter()
            .find(|b| b.label == key)
            .map(|b| b.amount)
    };
    // Free lane today = muse-ember-1.1-free tokens only (Kimi plan excluded).
    assert_eq!(
        amount_of("balance.openCodeFreeTokensToday"),
        Some((42_689 + 1_776 + 3_942 + 10_000) as f64)
    );
    // Free lane 7d = big-pickle (1500) + flint-v1.1-free (2500); paid GPT excluded.
    assert_eq!(amount_of("balance.openCodeFreeTokens7d"), Some(4000.0));
    // Prompt counts come ONLY from the provider-filtered DB count, never
    // from the unfiltered global `stats.prompts` (12 / 40).
    assert_eq!(amount_of("balance.openCodePromptsToday"), Some(5.0));
    assert_eq!(amount_of("balance.openCodePrompts7d"), Some(30.0));
    assert_eq!(amount_of("balance.openCodeTokensToday"), None);
    assert_eq!(amount_of("balance.openCodeCost7d"), None);
    assert!(snap.balances.iter().all(|b| b.currency != "requests-left"));
    // Active free-limit 429: RateLimited + reset timestamp, fresh balances kept.
    assert_eq!(
        snap.status,
        SnapshotStatus::RateLimited {
            retry_after_secs: Some(600)
        }
    );
    assert_eq!(snap.detail.as_deref(), Some("detail.openCodeFreeLimited"));
    assert_eq!(snap.detail_value, Some(1_761_000_600));
    assert!(!snap.stale);
}

#[test]
fn free_monitor_filters_failed_opencode_sessions_and_extracts_429_reset() {
    let now_ms = 1_796_953_200_000i64;
    let sessions = r#"{
      "location": {"directory": "/w"},
      "data": [
        {"id":"ses_ok","outcome":"succeeded","model":{"id":"muse-ember-1.1-free","providerID":"opencode"},"time":{"created":1,"updated":1796953190000}},
        {"id":"ses_paid","outcome":"failed","model":{"id":"kimi-for-coding","providerID":"kimi-code-plan-global"},"time":{"created":1,"updated":1796953190000}},
        {"id":"ses_old","outcome":"failed","model":{"id":"muse-ember-1.1-free","providerID":"opencode"},"time":{"created":1,"updated":1796000000000}},
        {"id":"ses_bad/../id","outcome":"failed","model":{"id":"muse-ember-1.1-free","providerID":"opencode"},"time":{"created":1,"updated":1796953190000}},
        {"id":"ses_failed_1","outcome":"failed","model":{"id":"muse-ember-1.1-free","providerID":"opencode"},"time":{"created":1,"updated":1796953190000}}
      ]
    }"#;
    assert_eq!(
        parse_failed_free_sessions(sessions, now_ms).unwrap(),
        vec!["ses_failed_1".to_string()]
    );
    assert!(parse_failed_free_sessions("{bad", now_ms).is_err());

    // Real 2026-12-11 shape: 01:38:24.063Z + retryAfterMs(22h32m) -> 2026-12-12T00:10:24Z.
    let messages = r#"{
      "location": {"directory": "/w"},
      "data": [
        {"id":"m1","type":"user","time":{"created":1796953000000},"content":[{"type":"text","text":"secret prompt must not be read"}]},
        {"id":"m2","type":"idle","outcome":"failed","time":{"created":1796953104063},"error":{"type":"provider.free-limit","status":429,"message":"Free usage limit reached","retryAfterMs":81120000,"response":{"body":"{\"error\":{\"type\":\"FreeUsageLimitError\"}}"}}}
      ]
    }"#;
    let limit = parse_free_limit_from_messages(messages).expect("429 detected");
    assert_eq!(limit.resets_at_unix, 1_797_034_224);

    // Non-429 idle failure is NOT a free-limit signal.
    let other = r#"{"data":[{"id":"m3","type":"idle","outcome":"failed","time":{"created":1796953104063},"error":{"type":"provider.auth","status":401}}]}"#;
    assert_eq!(parse_free_limit_from_messages(other), None);

    // Fallback reset lands on next 00:10 UTC.
    assert_eq!(fallback_free_reset_unix(1_797_277_200), 1_797_293_400); // 19:40Z -> 00:10Z next day
    assert_eq!(fallback_free_reset_unix(1_797_293_300), 1_797_293_400); // 00:08:20Z -> 00:10Z same day
    assert_eq!(fallback_free_reset_unix(1_797_293_400), 1_797_379_800); // 00:10Z -> next day
}

#[test]
fn opencode_lane_excludes_third_party_tokens_and_cost() {
    let stats = parse_usage_stats(
        r#"{
          "sessions": 5, "prompts": 99,
          "tokens": {"input": 106000, "output": 0, "reasoning": 0, "cache": {"read": 0, "write": 0}},
          "cost": 9.0,
          "models": [
            {"model":{"id":"muse-ember-1.1-free","providerID":"opencode"},"steps":2,"tokens":{"input":1000,"output":200,"reasoning":0,"cache":{"read":300,"write":0}},"cost":0},
            {"model":{"id":"gpt-6.3-astra","providerID":"opencode"},"steps":1,"tokens":{"input":5000,"output":500,"reasoning":0,"cache":{"read":0,"write":0}},"cost":2.5},
            {"model":{"id":"kimi-for-coding","providerID":"kimi-code-plan-global"},"steps":3,"tokens":{"input":90000,"output":9000,"reasoning":0,"cache":{"read":0,"write":0}},"cost":6.5}
          ]
        }"#,
    )
    .unwrap();
    let lane = stats.opencode_lane();
    assert_eq!(lane.total_tokens, 1000 + 200 + 300 + 5000 + 500);
    assert_eq!(lane.cost_usd, 2.5);
    assert_eq!(stats.total_tokens(), 1500 + 5500 + 99000);
    assert_eq!(stats.cost_usd, 9.0);
}

#[test]
fn model_shares_merge_variants_and_exclude_third_party() {
    let week = parse_usage_stats(
        r#"{
          "models": [
            {"model":{"id":"muse-ember-1.1-free","providerID":"opencode","variant":"high"},"steps":2,"tokens":{"input":3000,"output":0,"reasoning":0,"cache":{"read":0,"write":0}},"cost":0},
            {"model":{"id":"muse-ember-1.1-free","providerID":"opencode","variant":"xhigh"},"steps":1,"tokens":{"input":1000,"output":0,"reasoning":0,"cache":{"read":0,"write":0}},"cost":0},
            {"model":{"id":"flint-v1.1-free","providerID":"opencode"},"steps":1,"tokens":{"input":0,"output":0,"reasoning":0,"cache":{"read":5000,"write":0}},"cost":0},
            {"model":{"id":"kimi-for-coding","providerID":"kimi-code-plan-global"},"steps":1,"tokens":{"input":99999,"output":0,"reasoning":0,"cache":{"read":0,"write":0}},"cost":0}
          ]
        }"#,
    )
    .unwrap();
    let shares = opencode_model_shares(&week);
    assert_eq!(shares.len(), 2);
    assert_eq!(shares[0].model_id, "flint-v1.1-free");
    assert_eq!(shares[0].total_tokens, 5000);
    assert!((shares[0].share_percent - 55.5555).abs() < 0.01);
    assert_eq!(shares[1].model_id, "muse-ember-1.1-free");
    assert_eq!(shares[1].total_tokens, 4000);
    assert!((shares[1].share_percent - 44.4444).abs() < 0.01);
}

#[test]
fn wsl_db_probe_json_parses_counts_and_optional_429() {
    let none = parse_wsl_db_probe_json(
        r#"{"prompts_today":0,"prompts_week":1072,"error_created_ms":null,"retry_after_ms":null}"#,
    )
    .unwrap();
    assert_eq!(none.prompts_today, 0);
    assert_eq!(none.prompts_week, 1072);
    assert_eq!(none.free_limit, None);

    let active = parse_wsl_db_probe_json(
        r#"{"prompts_today":4,"prompts_week":1080,"error_created_ms":1797295000000,"retry_after_ms":600000}"#,
    )
    .unwrap();
    assert_eq!(active.prompts_today, 4);
    assert_eq!(
        active.free_limit.map(|l| l.resets_at_unix),
        Some(1_797_295_600)
    );
    assert!(parse_wsl_db_probe_json("PY_OK 1").is_err());
}

#[test]
fn token_aggregates_build_zero_filled_24h_and_7d_grids() {
    let day_start = 1_797_292_800i64; // 2026-12-15T00:00:00Z
    let now = day_start + 12 * 3_600 + 34 * 60 + 56;
    let hour_start = now - now.rem_euclid(3_600);
    let rows = vec![
        // (hour_ms, model_id, is_free, tokens, cost) — already filtered to opencode
        (
            hour_start * 1000,
            "muse-ember-1.1-free".into(),
            true,
            1000,
            0.0,
        ),
        (
            (hour_start - 3600) * 1000,
            "gpt-6.3-astra".into(),
            false,
            9999,
            1.5,
        ),
        (
            (day_start - 86_400) * 1000,
            "flint-v1.1-free".into(),
            true,
            5000,
            0.25,
        ),
    ];
    let agg = build_token_aggregates(&rows, now, 0);
    assert_eq!(agg.hourly_24h.len(), 24);
    assert_eq!(agg.hourly_24h[23].bucket_start_unix, hour_start);
    assert_eq!(agg.hourly_24h[23].tokens, 1000);
    assert_eq!(agg.hourly_24h[22].tokens, 9999);
    assert_eq!(agg.hourly_24h.iter().map(|p| p.tokens).sum::<u64>(), 10999);

    assert_eq!(agg.daily_7d.len(), 7);
    assert_eq!(agg.daily_7d[6].bucket_start_unix, day_start);
    assert_eq!(agg.daily_7d[6].tokens, 10999);
    assert_eq!(agg.daily_7d[5].tokens, 5000);
    assert_eq!(agg.daily_7d.iter().map(|p| p.tokens).sum::<u64>(), 15999);

    assert_eq!(agg.today.free_tokens, 1000);
    assert_eq!(agg.today.lane_tokens, 10999);
    assert_eq!(agg.week.free_tokens, 6000);
    assert_eq!(agg.week.lane_tokens, 15999);
    assert!((agg.week.lane_cost - 1.75).abs() < 1e-9);
}

#[test]
fn local_day_start_and_token_buckets_follow_windows_utc_offset() {
    use core::history::local_day_start_unix;
    // 2026-12-15T00:30:00Z is 2026-12-14T19:30:00-05:00 (still Dec 14 in UTC-5).
    let now = 1_797_294_600i64;
    let utc5 = -5 * 3_600;
    assert_eq!(local_day_start_unix(now, 0), 1_797_292_800); // Dec 15 00:00 UTC
    assert_eq!(local_day_start_unix(now, utc5), 1_797_224_400); // Dec 14 05:00 UTC = Dec 14 00:00 UTC-5

    // A request at 2026-12-15T00:15:00Z (19:15 local Dec 14) belongs to
    // local Dec 14, not Dec 15.
    let rows = vec![(
        1_797_293_700_000i64,
        "muse-ember-1.1-free".into(),
        true,
        700,
        0.0,
    )];
    let agg = build_token_aggregates(&rows, now, utc5);
    assert_eq!(agg.daily_7d[6].bucket_start_unix, 1_797_224_400);
    assert_eq!(agg.daily_7d[6].tokens, 700);
    assert_eq!(agg.today.free_tokens, 700);
}

#[test]
fn wsl_db_probe_script_has_no_triple_quote_collisions() {
    let script = core::connectors::opencode::wsl_db_probe_py();
    // FREE_PROMPTS_SQL ends in 'opencode'; wrapping in r'''...''' would
    // produce '''' and a Python SyntaxError.
    assert!(!script.contains("''''"));
    assert!(script.contains("FREE_SQL = r\"\"\""));
    assert!(script.contains("LIMIT_SQL = r\"\"\""));
}
