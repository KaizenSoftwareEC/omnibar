//! ES/EN copy for the GPUI shell, loaded from the shared dictionaries
//! all surfaces use (`crates/gpui/locales/{en,es}.json`, embedded at build
//! time). Keys are flattened with dots (`settings.tabAccounts`); missing
//! keys fall back to English, then to the key itself (never a panic).

use std::collections::HashMap;

pub struct Locales {
    en: HashMap<String, String>,
    es: HashMap<String, String>,
}

fn flatten(prefix: &str, value: &serde_json::Value, out: &mut HashMap<String, String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, val) in map {
                let joined = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten(&joined, val, out);
            }
        }
        serde_json::Value::String(s) => {
            out.insert(prefix.to_string(), s.clone());
        }
        _ => {}
    }
}

fn load_one(source: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(source) {
        flatten("", &value, &mut out);
    }
    out
}

impl Locales {
    pub fn load() -> Self {
        Self {
            en: load_one(include_str!("../locales/en.json")),
            es: load_one(include_str!("../locales/es.json")),
        }
    }

    /// Process-wide shared dictionaries. Parsing both embedded JSON files
    /// costs real milliseconds; per-render callers (alert overlay, tray
    /// refresh/tooltip, notifications, minimal widget sizing) should reuse
    /// this instead of `load()`. The dictionaries are immutable after load.
    pub fn shared() -> &'static Self {
        static SHARED: std::sync::OnceLock<Locales> = std::sync::OnceLock::new();
        SHARED.get_or_init(Self::load)
    }

    pub fn t(&self, lang: &str, key: &str) -> String {
        let primary = if lang == "es" { &self.es } else { &self.en };
        primary
            .get(key)
            .or_else(|| self.en.get(key))
            .cloned()
            .unwrap_or_else(|| key.to_string())
    }

    /// Translate and substitute `{{name}}` placeholders (i18next style).
    pub fn t_repl(&self, lang: &str, key: &str, pairs: &[(&str, &str)]) -> String {
        let mut text = self.t(lang, key);
        for (name, value) in pairs {
            text = text.replace(&format!("{{{{{name}}}}}"), value);
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::Locales;

    #[test]
    fn shared_locales_are_a_process_wide_singleton() {
        assert!(std::ptr::eq(Locales::shared(), Locales::shared()));
        assert_eq!(
            Locales::shared().t("es", "stats.dailyTitle"),
            "Cambio de uso (7 días)"
        );
    }
}
