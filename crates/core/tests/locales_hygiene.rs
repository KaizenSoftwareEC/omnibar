fn flat(v: &serde_json::Value, p: &str, out: &mut Vec<(String, String)>) {
    match v {
        serde_json::Value::Object(m) => {
            for (k, val) in m {
                let key = if p.is_empty() {
                    k.clone()
                } else {
                    format!("{p}.{k}")
                };
                flat(val, &key, out);
            }
        }
        serde_json::Value::String(s) => out.push((p.to_string(), s.clone())),
        other => out.push((p.to_string(), other.to_string())),
    }
}

#[test]
fn locales_have_no_local_connector_or_newly_orphaned_keys() {
    let en: serde_json::Value =
        serde_json::from_str(include_str!("../../gpui/locales/en.json")).unwrap();
    let es: serde_json::Value =
        serde_json::from_str(include_str!("../../gpui/locales/es.json")).unwrap();
    let providers_rs = include_str!("../../gpui/src/settings/providers.rs");
    let mut failures = Vec::new();
    for (name, val) in [("en", &en), ("es", &es)] {
        let mut kv = vec![];
        flat(val, "", &mut kv);
        for (k, v) in &kv {
            if k.to_lowercase().contains("opencode") || v.to_lowercase().contains("opencode") {
                failures.push(format!("{name} opencode mention: {k}={v}"));
            }
        }
        for f in ["window.budget", "settings.authBadgeLocal"] {
            if kv.iter().any(|(k, _)| k == f) {
                failures.push(format!("{name} still has orphaned/local-only key {f}"));
            }
        }
    }
    if providers_rs.contains("\"settings.authBadgeLocal\"")
        || providers_rs.contains("Some(\"local\")")
    {
        failures.push(
            "providers.rs still has dead Some(\"local\") / authBadgeLocal local-account badge arms"
                .to_string(),
        );
    }
    assert!(
        failures.is_empty(),
        "locale/local-badge hygiene failures:\n{}",
        failures.join("\n")
    );
}
