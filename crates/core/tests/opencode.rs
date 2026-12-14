use core::connectors::opencode::{
    build_local_snapshot, parse_usage_limits, parse_usage_stats, parse_wsl_distro_list,
    OpenCodeEnvironment, OpenCodeLocalData,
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
        r#"{"sessions":2,"prompts":10,"tokens":{"input":1000,"output":200,"reasoning":0,"cache":{"read":3000,"write":0}},"cost":0.25,"models":[]}"#,
    )
    .unwrap();
    let week = parse_usage_stats(
        r#"{"sessions":9,"prompts":50,"tokens":{"input":5000,"output":1000,"reasoning":500,"cache":{"read":15000,"write":0}},"cost":1.5,"models":[]}"#,
    )
    .unwrap();
    let data = OpenCodeLocalData {
        limits,
        today,
        week,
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

    // Signed out of Console: zero fabricated quota bars, honest detail key.
    let signed_out = OpenCodeLocalData {
        limits: None,
        today: data.today.clone(),
        week: data.week.clone(),
    };
    let snap = build_local_snapshot("acc-1", None, &signed_out, 1_761_000_000);
    assert_eq!(snap.status, SnapshotStatus::Ok);
    assert!(snap.windows.is_empty());
    assert_eq!(snap.detail.as_deref(), Some("detail.openCodeStatsOnly"));
    assert_eq!(snap.balances.len(), 3);
}
