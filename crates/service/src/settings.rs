//! Persisted user settings: shape, validation, merge-update.

use crate::state::AppState;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// User configuration persisted next to the app (`settings.json` in the OS
/// config dir). The frontend mirrors language/theme from here so the tray
/// menu, widget and panel always agree.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// "en" | "es"
    pub language: String,
    /// Theme id from the token registry (`assets/themes.json`)
    pub theme: String,
    /// UI font option id or installed family name
    #[serde(default)]
    pub font: String,
    /// Mono font option id or installed family name
    #[serde(default)]
    pub mono_font: String,
    /// UI font weight (100-900, snapped to hundreds; default 400).
    #[serde(default)]
    pub font_weight: u16,
    /// UI font style: "normal" | "italic".
    #[serde(default)]
    pub font_style: String,
    /// UI font size in px (rem base for the whole shell; default 16).
    #[serde(default)]
    pub font_size: f32,
    /// Mono font size in px (default 13).
    #[serde(default)]
    pub mono_font_size: f32,
    /// Line height multiplier; <= 0 means GPUI default.
    #[serde(default)]
    pub line_height: f32,
    pub refresh_interval_minutes: u64,
    pub alert_threshold_percent: f64,
    /// Show the widget bar at startup (independent surface toggle).
    #[serde(default)]
    pub widget_on_startup: bool,
    /// Show the panel at startup (independent surface toggle).
    #[serde(default)]
    pub panel_on_startup: bool,
    /// Last dragged widget position (logical px origin); None = taskbar corner.
    #[serde(default)]
    pub widget_position: Option<(i32, i32)>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: "en".into(),
            theme: "gentle".into(),
            font: "system".into(),
            mono_font: "consolas".into(),
            font_weight: 400,
            font_style: "normal".into(),
            font_size: 16.0,
            mono_font_size: 13.0,
            line_height: 0.0,
            refresh_interval_minutes: 5,
            alert_threshold_percent: 20.0,
            widget_on_startup: false,
            panel_on_startup: false,
            widget_position: None,
        }
    }
}

impl AppSettings {
    pub(crate) fn normalized(mut self) -> Self {
        if !matches!(self.language.as_str(), "en" | "es") {
            self.language = "en".into();
        }
        if !matches!(
            self.theme.as_str(),
            "clay"
                | "clay-light"
                | "gentle"
                | "gentleman-cute"
                | "gentleman-sexy"
                | "studio"
                | "studio-light"
                // Animated example themes from Gentle Shell (see themes/registry.ts)
                | "aurora"
                | "cloud-drift"
                | "context-rain"
                | "egdev-pulso"
                | "fireflies"
                | "heavy-rain-forest"
                | "honu-lagoon"
                | "jellyfish"
                | "koi-pond"
                | "lantern-night"
                | "moonlit"
                | "neon-rain"
                | "panda"
                | "petals"
                | "rosefall"
                | "rosefall-pink"
                | "sakura-dusk"
                | "snow-cabin"
                | "star-voyage"
                | "tube-amp"
                | "oled-black"
                | "dracula"
                | "nord"
                | "tokyo-night"
                | "catppuccin-mocha"
                | "catppuccin-macchiato"
                | "gruvbox-dark"
                | "one-dark"
                | "solarized-dark"
                | "rose-pine"
                | "kanagawa"
                | "everforest"
                | "monokai"
                | "ayu-dark"
                | "night-owl"
                | "github-dark"
                | "material"
                | "synthwave-84"
                | "github-light"
                | "catppuccin-latte"
        ) {
            self.theme = "gentle".into();
        }
        // Font settings store either a curated option id or an installed
        // family name from list_fonts(); accept any non-empty short name.
        self.font = self.font.trim().to_string();
        if self.font.is_empty() || self.font.chars().count() > 80 {
            self.font = "system".into();
        }
        self.mono_font = self.mono_font.trim().to_string();
        if self.mono_font.is_empty() || self.mono_font.chars().count() > 80 {
            self.mono_font = "consolas".into();
        }
        self.font_weight =
            ((self.font_weight as f32 / 100.0).round() * 100.0).clamp(100.0, 900.0) as u16;
        if self.font_style != "italic" {
            self.font_style = "normal".into();
        }
        if !self.font_size.is_finite() || self.font_size <= 0.0 {
            self.font_size = 16.0;
        }
        self.font_size = self.font_size.clamp(10.0, 28.0);
        if !self.mono_font_size.is_finite() || self.mono_font_size <= 0.0 {
            self.mono_font_size = 13.0;
        }
        self.mono_font_size = self.mono_font_size.clamp(9.0, 24.0);
        if !self.line_height.is_finite() || self.line_height <= 0.0 {
            self.line_height = 0.0;
        } else {
            self.line_height = self.line_height.clamp(1.0, 2.5);
        }
        self.refresh_interval_minutes = self.refresh_interval_minutes.clamp(1, 1440);
        if !self.alert_threshold_percent.is_finite() {
            self.alert_threshold_percent = 20.0;
        }
        self.alert_threshold_percent = self.alert_threshold_percent.clamp(0.0, 100.0);
        self
    }

    pub(crate) fn load(path: &PathBuf) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<AppSettings>(&s).ok())
            .unwrap_or_default()
            .normalized()
    }

    pub(crate) fn save(&self, path: &PathBuf) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let body = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, body).map_err(|e| e.to_string())
    }
}

pub fn current_settings(state: &AppState) -> AppSettings {
    state.settings.lock().map(|s| s.clone()).unwrap_or_default()
}

pub(crate) fn persist_settings(state: &AppState, settings: &AppSettings) -> Result<(), String> {
    let path = state.settings_path.lock().ok().and_then(|p| p.clone());
    match path {
        Some(p) => settings.save(&p),
        None => Ok(()), // setup() has not resolved the config dir yet
    }
}

/// Merge-update patch for [`settings_update`] (shared by shell adapters).
#[derive(Debug, Default, Clone)]
pub struct SettingsPatch {
    pub language: Option<String>,
    pub theme: Option<String>,
    pub font: Option<String>,
    pub mono_font: Option<String>,
    pub font_weight: Option<u16>,
    pub font_style: Option<String>,
    pub font_size: Option<f32>,
    pub mono_font_size: Option<f32>,
    pub line_height: Option<f32>,
    pub refresh_interval_minutes: Option<u64>,
    pub alert_threshold_percent: Option<f64>,
    pub widget_on_startup: Option<bool>,
    pub panel_on_startup: Option<bool>,
    pub widget_position: Option<Option<(i32, i32)>>,
}

/// Merge-update persisted settings. Shells own side effects (events,
/// tray rebuilds).
pub fn settings_update(state: &AppState, patch: SettingsPatch) -> Result<AppSettings, String> {
    let mut updated = current_settings(state);
    if let Some(language) = patch.language {
        if !matches!(language.as_str(), "en" | "es") {
            return Err(format!("unsupported language: {language}"));
        }
        updated.language = language;
    }
    if let Some(theme) = patch.theme {
        updated.theme = theme;
    }
    if let Some(font) = patch.font {
        updated.font = font;
    }
    if let Some(mono_font) = patch.mono_font {
        updated.mono_font = mono_font;
    }
    if let Some(font_weight) = patch.font_weight {
        updated.font_weight = font_weight;
    }
    if let Some(font_style) = patch.font_style {
        updated.font_style = font_style;
    }
    if let Some(font_size) = patch.font_size {
        updated.font_size = font_size;
    }
    if let Some(mono_font_size) = patch.mono_font_size {
        updated.mono_font_size = mono_font_size;
    }
    if let Some(line_height) = patch.line_height {
        updated.line_height = line_height;
    }
    if let Some(refresh_interval_minutes) = patch.refresh_interval_minutes {
        updated.refresh_interval_minutes = refresh_interval_minutes;
    }
    if let Some(alert_threshold_percent) = patch.alert_threshold_percent {
        updated.alert_threshold_percent = alert_threshold_percent;
    }
    if let Some(widget_on_startup) = patch.widget_on_startup {
        updated.widget_on_startup = widget_on_startup;
    }
    if let Some(panel_on_startup) = patch.panel_on_startup {
        updated.panel_on_startup = panel_on_startup;
    }
    if let Some(widget_position) = patch.widget_position {
        updated.widget_position = widget_position;
    }
    let updated = updated.normalized();
    if let Ok(mut guard) = state.settings.lock() {
        *guard = updated.clone();
    }
    persist_settings(state, &updated)?;
    Ok(updated)
}
