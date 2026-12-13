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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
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

/// Apply persisted text style (weight, italic, line height) to a root
/// element builder. Children inherit text style fields they don't set,
/// so this cascades to every text element that doesn't override them.
/// (GPUI's text engine has no letter-spacing/tracking support.)
pub fn styled_text<E: gpui::Styled>(el: E, settings: &service::AppSettings) -> E {
    let el = el.font_weight(gpui::FontWeight(settings.font_weight as f32));
    let el = if settings.font_style == "italic" {
        el.italic()
    } else {
        el
    };
    if settings.line_height > 0.0 {
        el.line_height(gpui::relative(settings.line_height))
    } else {
        el
    }
}

/// Fill for selected/primary controls. Hover and active keep this fill
/// (never wash out to the lighter accent_2) so bg-colored text keeps its
/// contrast — the same rule as the selected sidebar subcategory row.
pub(crate) fn primary_fill(t: &ThemeTokens) -> u32 {
    t.accent
}

/// Push this theme's tokens into the gpui-component kit theme (colors +
/// font families + sizes), refreshing every window. Called at startup
/// and on every settings apply so kit controls follow the active theme.
pub fn apply_kit_theme(cx: &mut gpui::App, tokens: &ThemeTokens, settings: &service::AppSettings) {
    let t = *tokens;
    let font = resolve_font_family(&settings.font, false);
    let mono_font = resolve_font_family(&settings.mono_font, true);
    let font_size = settings.font_size;
    let mono_font_size = settings.mono_font_size;
    gpui_component::theme::Theme::update(cx, |theme| {
        let col = |v: u32| -> gpui::Hsla { gpui::rgb(v).into() };
        let c = &mut theme.colors;
        c.background = col(t.bg);
        // The kit Root paints this background under every surface.
        // Panel/Settings/Overlay cover it with their own opaque roots,
        // so it can safely carry the widget's translucency: the widget
        // paints no background of its own and shows this through.
        c.background.a = settings.widget_bg_opacity as f32 / 100.0;
        c.foreground = col(t.text);
        c.primary = col(t.accent);
        c.primary_hover = col(primary_fill(&t));
        c.primary_active = col(primary_fill(&t));
        c.primary_foreground = col(t.bg);
        c.secondary = col(t.bar_track);
        c.secondary_hover = col(t.surface_edge);
        c.secondary_active = col(t.bar_track);
        c.secondary_foreground = col(t.text);
        c.muted = col(t.bar_track);
        c.muted_foreground = col(t.text_dim);
        c.accent = col(t.bar_track);
        c.accent_foreground = col(t.text);
        c.border = col(t.surface_edge);
        c.input = col(t.surface);
        c.ring = col(t.accent);
        c.caret = col(t.accent);
        c.popover = col(t.surface);
        c.popover_foreground = col(t.text);
        c.list = col(t.surface);
        c.list_hover = col(t.bar_track);
        c.list_active = col(t.bar_track);
        c.list_active_border = col(t.surface_edge);
        c.list_highlight_foreground = col(t.accent);
        c.button = col(t.bar_track);
        c.button_hover = col(t.surface_edge);
        c.button_active = col(t.bar_track);
        c.button_foreground = col(t.text);
        c.button_primary = col(t.accent);
        c.button_primary_hover = col(primary_fill(&t));
        c.button_primary_active = col(primary_fill(&t));
        c.button_primary_foreground = col(t.bg);
        c.button_secondary = col(t.bar_track);
        c.button_secondary_hover = col(t.surface_edge);
        c.button_secondary_active = col(t.bar_track);
        c.button_secondary_foreground = col(t.text);
        c.button_danger = col(t.critical);
        c.button_danger_hover = col(t.critical);
        c.button_danger_active = col(t.critical);
        c.button_danger_foreground = col(t.bg);
        c.danger = col(t.critical);
        c.danger_foreground = col(t.bg);
        c.success = col(t.ok);
        c.success_foreground = col(t.bg);
        c.warning = col(t.warn);
        c.warning_foreground = col(t.bg);
        c.info = col(t.accent_2);
        c.info_foreground = col(t.bg);
        c.link = col(t.accent);
        c.sidebar = col(t.surface);
        c.sidebar_foreground = col(t.text);
        c.sidebar_accent = col(t.accent);
        c.sidebar_accent_foreground = col(t.bg);
        c.sidebar_border = col(t.surface_edge);
        c.sidebar_primary = col(t.accent);
        c.sidebar_primary_foreground = col(t.bg);
        c.title_bar = col(t.bg);
        c.tab_bar = col(t.surface);
        // Transparent track, solid theme thumb. The kit scrollbar reads
        // the legacy tokens copy, not colors.*, so set both.
        c.scrollbar = gpui::transparent_black();
        c.scrollbar_thumb = col(t.text_dim);
        c.scrollbar_thumb_hover = col(t.accent);
        theme.tokens.scrollbar.background = gpui::transparent_black().into();
        theme.tokens.scrollbar_thumb.background = col(t.text_dim).into();
        theme.tokens.scrollbar_thumb_hover.background = col(t.accent).into();
        // Show only while scrolling (kit default on Windows is Always,
        // which paints a thumb even when content fits).
        theme.scrollbar_mode = gpui_component::scroll::ScrollbarMode::Scrolling;
        c.slider_thumb = col(t.accent);
        c.slider_bar = col(t.accent);
        c.progress_bar = col(t.accent);
        c.switch = col(t.bar_track);
        c.switch_thumb = col(t.text);
        c.selection = {
            let mut s: gpui::Hsla = gpui::rgb(t.accent).into();
            s.a = 0.35;
            s
        };
        theme.font_family = gpui::SharedString::from(font);
        theme.mono_font_family = gpui::SharedString::from(mono_font);
        theme.font_size = gpui::px(font_size);
        theme.mono_font_size = gpui::px(mono_font_size);
    });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_hover_keeps_accent_fill() {
        // Selected/primary controls must not wash out on hover: the
        // hover fill stays the accent (with bg-colored text), never
        // the lighter accent_2.
        assert_ne!(GENTLE_FALLBACK.accent, GENTLE_FALLBACK.accent_2);
        assert_eq!(primary_fill(&GENTLE_FALLBACK), GENTLE_FALLBACK.accent);
    }
}
