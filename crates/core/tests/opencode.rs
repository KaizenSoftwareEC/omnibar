use core::connectors::opencode::{
    kimi_international_for, parse_auth_export, parse_auth_list, parse_legacy_auth_json,
    parse_wsl_distro_list, upstream_for, OpenCodeEnvironment, OpenCodeSecret,
};
use core::ProviderId;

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

    // wsl.exe -l -q may omit the BOM and pad with NULs; odd byte never panics.
    let mut no_bom = utf16le_bytes("openSUSE-Tumbleweed\r\nUbuntu\r\n", false);
    no_bom.push(0);
    assert_eq!(
        parse_wsl_distro_list(&no_bom),
        vec!["openSUSE-Tumbleweed", "Ubuntu"]
    );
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
fn auth_list_parses_v2_metadata_without_secrets() {
    let json = r#"[
      {
        "id": "kimi-code-plan-global",
        "name": "Kimi For Coding (kimi.ai)",
        "connections": [
          {"type": "credential", "id": "cred_01", "label": "Kimi For Coding (kimi.ai)", "method": "key"}
        ]
      },
      {
        "id": "anthropic",
        "name": "Anthropic",
        "connections": [
          {"type": "credential", "id": "cred_02", "label": "Work", "method": "oauth"},
          {"type": "credential", "id": "cred_03", "label": "Personal", "method": "oauth"}
        ]
      },
      {"id": "empty", "name": "Empty", "connections": []}
    ]"#;
    let metas = parse_auth_list(json).unwrap();
    assert_eq!(metas.len(), 3);
    assert_eq!(metas[0].integration_id, "kimi-code-plan-global");
    assert_eq!(metas[0].connection_id, "cred_01");
    assert_eq!(metas[0].method, "key");
    assert_eq!(metas[1].label, "Work");
    assert_eq!(metas[2].method, "oauth");
    assert!(parse_auth_list("{not json").is_err());
}

#[test]
fn auth_export_drops_refresh_token_and_maps_upstream() {
    let json = r#"[
      {
        "id": "cred_02",
        "integrationID": "anthropic",
        "label": "Work",
        "active": true,
        "value": {
          "type": "oauth",
          "methodID": "claude-pro",
          "refresh": "rt_super_secret_refresh",
          "access": "sk-ant-oat-access",
          "expires": 1761735358000
        }
      },
      {
        "id": "cred_01",
        "integrationID": "kimi-code-plan-global",
        "label": "Kimi For Coding (kimi.ai)",
        "active": true,
        "value": {"type": "api", "key": "sk-kimi-key"}
      },
      {
        "id": "cred_99",
        "integrationID": "example",
        "label": "WellKnown",
        "active": false,
        "value": {"type": "wellknown", "key": "TOKEN", "token": "ignored"}
      }
    ]"#;
    let creds = parse_auth_export(json).unwrap();
    assert_eq!(creds.len(), 2);

    // OAuth import keeps access + expiry ONLY: a shared refresh token must
    // never enter OmniBar's vault where a 401 retry could rotate it and
    // invalidate OpenCode's own session (SECURITY.md).
    let oauth = &creds[0];
    assert!(oauth.secret.is_oauth());
    assert!(!format!("{oauth:?}").contains("rt_super_secret_refresh"));
    let tokens = oauth.clone().secret.into_token_set();
    assert_eq!(tokens.access_token, "sk-ant-oat-access");
    assert_eq!(tokens.refresh_token, None);
    assert_eq!(tokens.expires_at_unix, Some(1_761_735_358));
    assert_eq!(
        upstream_for(&oauth.integration_id, true),
        Some(ProviderId::Claude)
    );

    let api = &creds[1];
    let tokens = api.clone().secret.into_token_set();
    assert_eq!(tokens.access_token, "sk-kimi-key");
    assert_eq!(tokens.refresh_token, None);
    assert_eq!(tokens.expires_at_unix, None);
    assert_eq!(
        upstream_for(&api.integration_id, false),
        Some(ProviderId::Kimi)
    );
}

#[test]
fn upstream_mapping_and_kimi_region_are_explicit() {
    assert_eq!(upstream_for("anthropic", false), Some(ProviderId::Claude));
    assert_eq!(upstream_for("openai", true), Some(ProviderId::Codex));
    assert_eq!(upstream_for("openai-codex", true), Some(ProviderId::Codex));
    assert_eq!(
        upstream_for("kimi-code-plan-global", false),
        Some(ProviderId::Kimi)
    );
    assert_eq!(
        upstream_for("kimi-code-plan", false),
        Some(ProviderId::Kimi)
    );
    assert_eq!(upstream_for("google", true), Some(ProviderId::Antigravity));
    // A plain Gemini API key has no Antigravity Cloud Code quota buckets.
    assert_eq!(upstream_for("google", false), None);
    assert_eq!(upstream_for("meta", false), None);
    assert_eq!(upstream_for("custom-openai-compatible", false), None);

    assert_eq!(kimi_international_for("kimi-code-plan-global"), Some(true));
    assert_eq!(kimi_international_for("kimi-code-plan"), Some(false));
    assert_eq!(kimi_international_for("kimi-code"), None);
    assert_eq!(kimi_international_for("anthropic"), None);
}

#[test]
fn legacy_v1_auth_json_parses_supported_entries_and_skips_rest() {
    let json = r#"{
      "anthropic": {"type": "oauth", "refresh": "rt_old", "access": "at_old", "expires": 1761735358000},
      "openai": {"type": "api", "key": "sk-openai"},
      "https://example.com/": {"type": "wellknown", "key": "TOKEN", "token": "tok"},
      "broken": {"type": "unknown"}
    }"#;
    let mut creds = parse_legacy_auth_json(json);
    creds.sort_by(|a, b| a.integration_id.cmp(&b.integration_id));
    assert_eq!(creds.len(), 2);
    assert_eq!(creds[0].integration_id, "anthropic");
    assert_eq!(
        creds[0].secret,
        OpenCodeSecret::OAuth {
            access: "at_old".into(),
            expires_ms: Some(1_761_735_358_000)
        }
    );
    assert_eq!(creds[1].integration_id, "openai");
    assert_eq!(creds[1].secret, OpenCodeSecret::ApiKey("sk-openai".into()));
    assert!(parse_legacy_auth_json("{bad").is_empty());
}

#[test]
fn wsl_utf16le_boundaries_and_dedupe() {
    assert!(parse_wsl_distro_list(&[]).is_empty());
    assert!(parse_wsl_distro_list(&[0xFF, 0xFE]).is_empty());
    assert!(parse_wsl_distro_list(&[0xFF]).is_empty());
    let raw = utf16le_bytes(
        "Ubuntu\r\nubuntu\r\nDocker-Desktop\r\nDOCKER-DESKTOP-DATA\r\ndocker-desktop-2\r\nUbuntu-日本語\r\n",
        true,
    );
    assert_eq!(
        parse_wsl_distro_list(&raw),
        vec!["Ubuntu", "ubuntu", "docker-desktop-2", "Ubuntu-日本語"]
    );
    let mut nul_padded = utf16le_bytes("  Debian \0\r\n\0\r\n", false);
    nul_padded.push(0x41);
    assert_eq!(parse_wsl_distro_list(&nul_padded), vec!["Debian"]);
}

#[test]
fn v2_auth_export_accepts_key_tag_and_skips_external() {
    // Real OpenCode v2.5.1 `auth export` uses `type: "key"` (whereas the
    // legacy v1 auth.json and migration used `type: "api"`).
    let json = r#"[
      {"id":"cred_1","integrationID":"kimi-code-plan-global","label":"Kimi For Coding (kimi.ai)","active":true,"value":{"type":"key","key":"sk-live-shape"}},
      {"id":"cred_2","integrationID":"github-copilot","label":"Copilot","active":true,"value":{"type":"external","methodID":"github"}}
    ]"#;
    let creds = parse_auth_export(json).unwrap();
    assert_eq!(creds.len(), 1);
    assert_eq!(
        creds[0].secret,
        OpenCodeSecret::ApiKey("sk-live-shape".into())
    );
    assert_eq!(
        upstream_for(&creds[0].integration_id, false),
        Some(ProviderId::Kimi)
    );
}

#[test]
fn malformed_and_hostile_auth_payloads_fail_closed_without_leaking() {
    for bad in ["", "null", "{}", "[1]", r#"[{"name":"NoId"}]"#] {
        assert_eq!(
            parse_auth_list(bad).unwrap_err(),
            "invalid opencode auth list"
        );
    }
    for bad in [
        "",
        "null",
        "{}",
        "[1]",
        r#"[{"id":"c1","integrationID":"anthropic"}]"#,
    ] {
        assert_eq!(
            parse_auth_export(bad).unwrap_err(),
            "invalid opencode auth export"
        );
    }

    // A malformed sibling row must not hide valid rows.
    let mixed = r#"[
        {"id":"c1","integrationID":"anthropic","label":"Work","active":true,"value":{"type":"api","key":"sk-ok"}},
        {"id":"c2","integrationID":"anthropic"}
    ]"#;
    assert_eq!(parse_auth_export(mixed).unwrap().len(), 1);

    let list = r#"[
        {"id":"anthropic","connections":[
            {"type":"credential","id":"c1","label":"","method":"oauth","access":"leak-me"},
            {"type":"env","id":"c2","label":"Env","method":"key"},
            {"type":"wellknown","id":"c3","label":"WK","method":"key"}
        ]}
    ]"#;
    let rows = parse_auth_list(list).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "anthropic");
    assert_eq!(rows[0].label, "anthropic");
    assert!(!format!("{rows:?}").contains("leak-me"));

    let export = r#"[
        {"id":"c1","integrationID":"anthropic","label":"Work","active":true,"value":{"type":"oauth","access":"at-1","refresh":"rt-1","expires":1761735358999}},
        {"id":"c2","integrationID":"anthropic","label":"Zero","active":true,"value":{"type":"oauth","access":"at-2","refresh":"rt-2","expires":0}},
        {"id":"c3","integrationID":"anthropic","label":"Blank","active":true,"value":{"type":"api","key":"   "}}
    ]"#;
    let creds = parse_auth_export(export).unwrap();
    assert_eq!(creds.len(), 2);
    let t0 = creds[0].secret.clone().into_token_set();
    assert_eq!(t0.expires_at_unix, Some(1_761_735_358));
    let ser = serde_json::to_string(&t0).unwrap();
    assert!(!ser.contains("rt-1") && !ser.contains("refresh"));
    assert_eq!(
        creds[1].secret.clone().into_token_set().expires_at_unix,
        None
    );
    assert_eq!(upstream_for("google", false), None);
    assert_eq!(upstream_for("github-copilot", true), None);
}
