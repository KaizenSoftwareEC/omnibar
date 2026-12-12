//! Theme token registry for the GPUI shell.
//!
//! Generated from the Gentle Shell theme catalog (CSS token blocks
//! resolved to solids: gradients take their first stop, `color-mix(...
//! transparent)` blends over the theme bg; plus scene/sky/veil metadata)
//! into `assets/themes.json`. Runtime lookup is a parse-once map;
//! unknown ids fall back to Gentle. Regenerate the JSON when the upstream
//! catalog changes.

use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default)]
#[allow(dead_code)] // ok/warn tokens are chart data, kept in the registry now
pub struct ThemeTokens {
    pub bg: u32,
    pub surface: u32,
    pub surface_edge: u32,
    pub text: u32,
    pub text_dim: u32,
    pub accent: u32,
    pub accent_2: u32,
    pub ok: u32,
    pub warn: u32,
    pub critical: u32,
    pub bar_track: u32,
}

#[derive(Clone, Debug)]
#[allow(dead_code)] // veil feeds scene dimming when the remaining scenes land
pub struct ThemeInfo {
    pub tokens: ThemeTokens,
    /// Animated scene id (from registry.ts), if this theme paints one.
    pub scene: Option<String>,
    /// Sky gradient stops (hex as u32), first = top.
    pub sky: Vec<u32>,
    pub veil: Option<f32>,
}

const GENTLE_FALLBACK: ThemeTokens = ThemeTokens {
    bg: 0x06080f,
    surface: 0x0d0f14,
    surface_edge: 0x313342,
    text: 0xf3f6f9,
    text_dim: 0x5c6170,
    accent: 0x7fb4ca,
    accent_2: 0xa3b5d6,
    ok: 0xb7cc85,
    warn: 0xdeba87,
    critical: 0xcb7c94,
    bar_track: 0x161d2e,
};

fn hex(value: &str) -> u32 {
    let cleaned = value.trim().trim_start_matches('#');
    u32::from_str_radix(cleaned, 16).unwrap_or(0)
}

fn registry() -> &'static HashMap<String, ThemeInfo> {
    static REGISTRY: OnceLock<HashMap<String, ThemeInfo>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let parsed: HashMap<String, serde_json::Value> =
            serde_json::from_str(include_str!("../assets/themes.json")).unwrap_or_default();
        parsed
            .into_iter()
            .map(|(id, v)| {
                let tokens = ThemeTokens {
                    bg: hex(v["bg"].as_str().unwrap_or("#000000")),
                    surface: hex(v["surface"].as_str().unwrap_or("#000000")),
                    surface_edge: hex(v["surface_edge"].as_str().unwrap_or("#000000")),
                    text: hex(v["text"].as_str().unwrap_or("#ffffff")),
                    text_dim: hex(v["text_dim"].as_str().unwrap_or("#888888")),
                    accent: hex(v["accent"].as_str().unwrap_or("#7fb4ca")),
                    accent_2: hex(v["accent_2"].as_str().unwrap_or("#a3b5d6")),
                    ok: hex(v["ok"].as_str().unwrap_or("#b7cc85")),
                    warn: hex(v["warn"].as_str().unwrap_or("#deba87")),
                    critical: hex(v["critical"].as_str().unwrap_or("#cb7c94")),
                    bar_track: hex(v["bar_track"].as_str().unwrap_or("#161d2e")),
                };
                let info = ThemeInfo {
                    tokens,
                    scene: v["scene"].as_str().map(str::to_string),
                    sky: v["sky"]
                        .as_array()
                        .map(|arr| arr.iter().filter_map(|s| s.as_str().map(hex)).collect())
                        .unwrap_or_default(),
                    veil: v["veil"].as_f64().map(|f| f as f32),
                };
                (id, info)
            })
            .collect()
    })
}

/// Full info for a theme id; unknown ids resolve to Gentle.
pub fn theme(id: &str) -> ThemeInfo {
    let registry = registry();
    registry
        .get(id)
        .or_else(|| registry.get("gentle"))
        .cloned()
        .unwrap_or(ThemeInfo {
            tokens: GENTLE_FALLBACK,
            scene: None,
            sky: Vec::new(),
            veil: None,
        })
}

/// Just the color tokens for a theme id.
pub fn theme_tokens(id: &str) -> ThemeTokens {
    theme(id).tokens
}

/// Map a stored font setting (curated id or installed family name) to a
/// GPUI font family. Curated ids come from the former font registry:
/// `system` → Segoe UI, `consolas` → Consolas; anything else is treated
/// as an installed family name (Settings enumerates real families).
pub fn resolve_font_family(stored: &str, mono: bool) -> String {
    match stored.trim() {
        "" | "system" => {
            if mono {
                "Consolas".to_string()
            } else {
                "Segoe UI".to_string()
            }
        }
        "consolas" => "Consolas".to_string(),
        other => other.to_string(),
    }
}
