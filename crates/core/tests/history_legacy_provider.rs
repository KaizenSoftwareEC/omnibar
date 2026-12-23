use core::history::parse_history_lines;
use core::ProviderId;

#[test]
fn legacy_opencode_lines_never_affect_other_samples_or_collapse() {
    let kimi_t0 = r#"{"provider":"kimi","account_id":"default","window_id":"5h","window_label":"window.5h","used_percent":10.0,"sampled_at_unix":1000}"#;
    let kimi_t30 = r#"{"provider":"kimi","account_id":"default","window_id":"5h","window_label":"window.5h","used_percent":12.0,"sampled_at_unix":1030}"#;
    let oc1 = r#"{"provider":"opencode","account_id":"default","window_id":"5h","window_label":"window.budget","used_percent":99.0,"sampled_at_unix":1005}"#;
    let oc2 = r#"{"provider":"opencode","account_id":"acc-1","window_id":"budget","window_label":"window.budget","used_percent":40.0,"sampled_at_unix":1020,"extra":"ignored"}"#;
    let oc_case = r#"{"provider":"OpenCode","account_id":"acc-1","window_id":"5h","window_label":"5h","used_percent":40.0,"sampled_at_unix":1020}"#;
    let legacy_kimi_no_acc = r#"{"provider":"kimi","window_id":"weekly","window_label":"window.7d","used_percent":55.0,"sampled_at_unix":1010}"#;
    let codex = r#"{"provider":"codex","account_id":"a","window_id":"weekly","window_label":"window.7d","used_percent":22.0,"sampled_at_unix":1002}"#;
    let claude = r#"{"provider":"claude","window_id":"5h","window_label":"window.5h","used_percent":33.0,"sampled_at_unix":1003}"#;
    let anti = r#"{"provider":"antigravity","window_id":"gemini-5h","window_label":"window.5h","used_percent":44.0,"sampled_at_unix":1004}"#;

    let mixed = format!("\n{oc1}\n{kimi_t0}\n{oc_case}\n{{bad json\nnull\n{oc2}\n{kimi_t30}\n{legacy_kimi_no_acc}\n{codex}\n{claude}\n{anti}\n");
    let clean = format!("{kimi_t0}\n{kimi_t30}\n{legacy_kimi_no_acc}\n{codex}\n{claude}\n{anti}\n");

    let got: Vec<serde_json::Value> = parse_history_lines(&mixed)
        .iter()
        .map(|s| serde_json::to_value(s).unwrap())
        .collect();
    let expected: Vec<serde_json::Value> = parse_history_lines(&clean)
        .iter()
        .map(|s| serde_json::to_value(s).unwrap())
        .collect();
    assert_eq!(
        got, expected,
        "opencode lines changed parse/collapse outcome"
    );
    assert_eq!(got.len(), 5, "unexpected sample count: {got:?}");
    assert!(got
        .iter()
        .any(|v| v["provider"] == "kimi" && v["used_percent"] == 12.0 && v["window_id"] == "5h"));
    assert!(got.iter().any(|v| v["provider"] == "kimi"
        && v["account_id"] == "default"
        && v["window_id"] == "weekly"));
    assert!(got.iter().all(|v| v["provider"] != "opencode"));

    for bad in ["\"opencode\"", "\"OpenCode\"", "\"local\""] {
        assert!(
            serde_json::from_str::<ProviderId>(bad).is_err(),
            "{bad} must not deserialize"
        );
    }
    for (s, v) in [
        ("antigravity", ProviderId::Antigravity),
        ("claude", ProviderId::Claude),
        ("codex", ProviderId::Codex),
        ("kimi", ProviderId::Kimi),
    ] {
        let p: ProviderId = serde_json::from_str(&format!("\"{s}\"")).unwrap();
        assert_eq!(p, v);
        assert_eq!(p.vault_id(), s);
    }
}
