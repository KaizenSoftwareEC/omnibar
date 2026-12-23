use service::{
    auth_login_status, cancel_login, current_settings, settings_update, AppSettings, AppState,
    SettingsPatch,
};

#[test]
fn legacy_12_settings_and_public_parse_provider_upgrade_safety() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("verify-s3-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let legacy = r#"{
        "language": "es",
        "theme": "nord",
        "device_id": "dev-123",
        "alert_threshold_percent": 33.0,
        "local_accounts": {
            "opencode:acc-1": {"connector": "opencode", "environment": "wsl:Ubuntu"},
            "opencode:acc-2": {"connector": "opencode", "environment": "windows"}
        },
        "provider_accounts": [
            {"provider": "opencode", "id": "acc-1", "label": "OC1"},
            {"provider": " OPENCODE ", "id": "acc-2"},
            {"provider": "kimi", "id": "default", "label": "Trabajo"},
            {"provider": "codex", "id": "acc-2", "label": "Codex 2"},
            {"provider": "claude", "id": "c1"},
            {"provider": "antigravity", "id": "ag1"}
        ],
        "provider_thresholds": {
            "opencode": {"custom_percent": 77.0, "disabled": false},
            "kimi": {"custom_percent": 15.0, "disabled": true},
            "codex": {"custom_percent": 25.5, "disabled": false}
        }
    }"#;
    std::fs::write(dir.join("settings.json"), legacy).unwrap();
    let now = service::now_unix();
    let lines = format!(
        "{{\"provider\":\"opencode\",\"window_id\":\"budget\",\"window_label\":\"window.budget\",\"used_percent\":88.0,\"sampled_at_unix\":{now}}}\n{{\"provider\":\"kimi\",\"window_id\":\"5h\",\"window_label\":\"window.5h\",\"used_percent\":12.5,\"sampled_at_unix\":{now}}}\n"
    );
    std::fs::write(dir.join("history.jsonl"), lines).unwrap();

    let state = AppState::new();
    state.load_from_config_dir(&dir);
    let s = current_settings(&state);
    assert_eq!(s.language, "es");
    assert_eq!(s.theme, "nord");
    assert_eq!(s.device_id.as_deref(), Some("dev-123"));
    assert_eq!(s.alert_threshold_percent, 33.0);
    assert_eq!(s.provider_accounts.len(), 4, "{:?}", s.provider_accounts);
    assert_eq!(s.provider_accounts[0].provider, "kimi");
    assert_eq!(s.provider_accounts[0].label.as_deref(), Some("Trabajo"));
    assert_eq!(s.provider_accounts[1].provider, "codex");
    assert_eq!(s.provider_accounts[2].provider, "claude");
    assert_eq!(s.provider_accounts[3].provider, "antigravity");
    assert_eq!(s.provider_thresholds.len(), 2);
    assert_eq!(s.provider_thresholds["kimi"].custom_percent, Some(15.0));
    assert_eq!(s.provider_thresholds["kimi"].disabled, true);
    assert_eq!(s.provider_thresholds["codex"].custom_percent, Some(25.5));
    let ser = serde_json::to_string(&s).unwrap();
    assert!(
        !ser.contains("local_accounts") && !ser.to_lowercase().contains("opencode"),
        "{ser}"
    );
    assert_eq!(
        state.history.lock().unwrap().len(),
        1,
        "only kimi history sample kept"
    );

    let before = std::fs::read(dir.join("settings.json")).unwrap();
    let res = settings_update(
        &state,
        SettingsPatch {
            language: Some("fr".into()),
            ..Default::default()
        },
    );
    assert_eq!(res.unwrap_err(), "unsupported language: fr");
    let after = std::fs::read(dir.join("settings.json")).unwrap();
    assert_eq!(
        before, after,
        "rejected settings_update mutated settings.json"
    );

    for bad in ["opencode", "OpenCode", "LOCAL"] {
        let expected = format!("unknown provider: {}", bad.to_ascii_lowercase());
        assert_eq!(
            auth_login_status(&state, bad.into(), "default".into()),
            Err(expected.clone())
        );
        assert_eq!(
            cancel_login(&state, bad.into(), "default".into()),
            Err(expected)
        );
    }
    for ok in ["antigravity", "claude", "codex", "kimi"] {
        assert_eq!(
            auth_login_status(&state, ok.into(), "default".into()),
            Ok("none".to_string())
        );
        assert_eq!(cancel_login(&state, ok.into(), "default".into()), Ok(()));
    }

    let direct: AppSettings = serde_json::from_str(legacy).unwrap();
    assert_eq!(direct.provider_accounts.len(), 6);

    let _ = std::fs::remove_dir_all(&dir);
}
