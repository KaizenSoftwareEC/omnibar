//! Persisted user settings: shape, validation, merge-update.

use crate::state::AppState;
use core::ProviderId;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

fn default_true() -> bool {
    true
}

fn default_max_providers() -> u64 {
    6
}

fn default_widget_opacity() -> u64 {
    100
}

fn default_widget_layout() -> String {
    "classic".to_string()
}

/// Default global hotkey combos (ROADMAP §3), canonical form.
pub const DEFAULT_PANEL_HOTKEY: &str = "ctrl+shift+k";
pub const DEFAULT_CYCLE_HOTKEY: &str = "ctrl+shift+c";

/// Canonicalize a hotkey combo string: modifiers (ctrl/alt/shift, each at
/// most once, at least one required) plus one key (single ASCII letter or
/// digit, or f1–f12), emitted lowercased in fixed ctrl+alt+shift order.
/// Returns None for anything else. Pure and persisted-form only: mapping to
/// OS virtual keys is the shell's job.
pub fn canonical_hotkey_combo(raw: &str) -> Option<String> {
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    let mut key: Option<String> = None;
    for part in raw.split('+') {
        let p = part.trim().to_ascii_lowercase();
        if p.is_empty() {
            return None;
        }
        match p.as_str() {
            "ctrl" => {
                if ctrl {
                    return None;
                }
                ctrl = true;
            }
            "alt" => {
                if alt {
                    return None;
                }
                alt = true;
            }
            "shift" => {
                if shift {
                    return None;
                }
                shift = true;
            }
            _ => {
                if key.is_some() {
                    return None;
                }
                let single =
                    p.len() == 1 && p.chars().next().is_some_and(|c| c.is_ascii_alphanumeric());
                let fnum = if p.len() > 1 && p.starts_with('f') {
                    p[1..].parse::<u32>().ok().filter(|n| (1..=12).contains(n))
                } else {
                    None
                };
                if single {
                    key = Some(p);
                } else if let Some(n) = fnum {
                    // Normalize f01 -> f1 so stored combos stay canonical.
                    key = Some(format!("f{n}"));
                } else {
                    return None;
                }
            }
        }
    }
    let key = key?;
    if !ctrl && !alt && !shift {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    if ctrl {
        parts.push("ctrl");
    }
    if alt {
        parts.push("alt");
    }
    if shift {
        parts.push("shift");
    }
    parts.push(&key);
    Some(parts.join("+"))
}

/// Per-provider alert threshold override, persisted by vault id ("claude", …).
/// `disabled` wins over `custom_percent`; neither set means follow the global
/// threshold. Absent providers follow the global threshold too.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderAlertSetting {
    pub custom_percent: Option<f64>,
    pub disabled: bool,
}

impl Default for ProviderAlertSetting {
    fn default() -> Self {
        Self {
            custom_percent: None,
            disabled: false,
        }
    }
}

/// A discovered app update persisted across restarts, so the banner
/// and download action survive within the 24 h check throttle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredUpdate {
    pub version: String,
    pub tag: String,
    pub html_url: String,
    pub asset_url: String,
    pub asset_name: String,
    pub asset_size: u64,
    pub asset_sha256: Option<String>,
}

/// Discrete auto-refresh choices in minutes (0 = Manual, ROADMAP §5).
pub const REFRESH_INTERVAL_CHOICES: [u64; 6] = [0, 1, 2, 5, 15, 30];

fn snap_refresh_interval(v: u64) -> u64 {
    // Nearest discrete choice; ties go to the smaller (less frequent) one,
    // so legacy free-form values (e.g. 1440) keep a sane cadence.
    REFRESH_INTERVAL_CHOICES
        .iter()
        .copied()
        .min_by_key(|c| (v.abs_diff(*c), *c))
        .unwrap_or(30)
}

fn clean_threshold(v: Option<f64>) -> Option<f64> {
    v.filter(|x| x.is_finite()).map(|x| x.clamp(0.0, 100.0))
}

/// One registered provider account (multi-account, ROADMAP §4). The id is
/// the vault account name ("default" for the legacy single credential,
/// generated ids for additional accounts); the label is display-only.
/// Hard cap on accounts per provider (ROADMAP §4). The implicit legacy
/// `default` account counts toward the cap when it carries a credential.
pub const MAX_ACCOUNTS_PER_PROVIDER: usize = 10;
/// Registry hygiene limits for account ids and display labels.
pub(crate) const MAX_ACCOUNT_ID_CHARS: usize = 64;
pub(crate) const MAX_ACCOUNT_LABEL_CHARS: usize = 40;

/// Valid registry account id: trimmed, non-empty, within the length cap,
/// and made only of `[A-Za-z0-9._-]`. Account ids are interpolated into
/// vault entry names (`{id}`, `{id}:refresh`) and export filenames, so
/// separators (`:`, `/`, `\`) from an imported/hand-edited settings file
/// must never survive — they would alias another account's refresh entry
/// or escape the export directory. Generated ids (`acc-<hex>`) and the
/// legacy `default` fit the allowlist.
fn clean_account_id(raw: &str) -> Option<String> {
    let id = raw.trim();
    if id.is_empty()
        || id.chars().count() > MAX_ACCOUNT_ID_CHARS
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return None;
    }
    Some(id.to_string())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountMeta {
    /// Provider vault id ("claude", "kimi", ...).
    pub provider: String,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Hide this account from the floating widget bar only (panel and
    /// snapshots are unaffected). Default visible.
    #[serde(default, skip_serializing_if = "is_false")]
    pub widget_hidden: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl Default for AccountMeta {
    fn default() -> Self {
        Self {
            provider: String::new(),
            id: String::new(),
            label: None,
            widget_hidden: false,
        }
    }
}

/// Where a `Local` provider account's credential came from (S3). Stored in
/// `AppSettings::local_accounts` keyed by `local_account_key` so `AccountMeta`
/// and older settings files stay untouched. Never holds secret material.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocalAccountSource {
    /// Connector id ("opencode").
    pub connector: String,
    /// Environment id ("windows" or "wsl:<distro>").
    pub environment: String,
    /// OpenCode integration id (e.g. "kimi-code-plan-global").
    pub integration_id: String,
    /// OpenCode credential connection id (e.g. "cred_...").
    pub connection_id: String,
    /// Vault id of the remote provider whose quota API is queried.
    pub upstream: String,
    /// How the source authenticates ("oauth" or "key"; empty in older files).
    #[serde(default)]
    pub auth_method: String,
}

/// Settings key for a local account's source metadata.
pub fn local_account_key(provider: ProviderId, account_id: &str) -> String {
    format!("{}:{account_id}", provider.vault_id())
}

/// User configuration persisted next to the app (`settings.json` in the OS
/// config dir). The frontend mirrors language/theme from here so the tray
/// menu, widget and panel always agree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// Auto-refresh cadence: discrete choices {0, 1, 2, 5, 15, 30} minutes;
    /// 0 = Manual (no periodic auto-refresh). Normalized by snapping.
    pub refresh_interval_minutes: u64,
    /// Low-power: auto-refresh at most every 30 minutes. Default off.
    #[serde(default)]
    pub low_power_enabled: bool,
    /// Adaptive: effective 1-minute interval while user activity is recent,
    /// configured interval while idle. Default off.
    #[serde(default)]
    pub refresh_adaptive_enabled: bool,
    /// Fetch fresh snapshots when the panel opens. Default on.
    #[serde(default = "default_true")]
    pub refresh_on_panel_open: bool,
    /// Panel display (ROADMAP §6): reset format "countdown" | "clock".
    #[serde(default)]
    pub reset_format: String,
    /// Minimal detail view: only session/weekly windows, no trend/daily/plan.
    #[serde(default)]
    pub minimal_mode: bool,
    /// Bars fill by used percent instead of remaining. Default off.
    #[serde(default)]
    pub bars_show_used: bool,
    /// Threshold marker ticks on quota bars. Default on.
    #[serde(default = "default_true")]
    pub show_threshold_markers: bool,
    /// Balance/credit lines on cards. Default on.
    #[serde(default = "default_true")]
    pub show_balances: bool,
    /// Today-change (spend) line in the detail view. Default on.
    #[serde(default = "default_true")]
    pub show_spend: bool,
    /// Overview card layout: "detailed" | "compact".
    #[serde(default)]
    pub overview_layout: String,
    /// Multi-account overview presentation: "segmented" (one card per
    /// account) | "stacked" (one card per provider, accounts stacked
    /// inside). Default "segmented" (pre-feature rendering).
    #[serde(default)]
    pub multi_account_layout: String,
    /// Max provider cards on the overview (1..=6). Default 6.
    #[serde(default = "default_max_providers")]
    pub overview_max_providers: u64,
    /// Global hotkey toggles the panel (ROADMAP §3). Default off.
    #[serde(default)]
    pub hotkey_panel_enabled: bool,
    /// Canonical combo for the panel hotkey. Default ctrl+shift+k.
    #[serde(default)]
    pub hotkey_panel_combo: String,
    /// Global hotkey cycles the visible provider. Default off.
    #[serde(default)]
    pub hotkey_cycle_enabled: bool,
    /// Canonical combo for the cycle hotkey. Default ctrl+shift+c.
    #[serde(default)]
    pub hotkey_cycle_combo: String,
    /// Kimi international (.ai) instead of .com endpoints. Default off.
    #[serde(default)]
    pub kimi_international: bool,
    /// Registered provider accounts (multi-account registry; secrets stay
    /// in the OS vault). Empty means the legacy implicit "default" account.
    #[serde(default)]
    pub provider_accounts: Vec<AccountMeta>,
    /// Source metadata for `Local` provider accounts (e.g. OpenCode).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub local_accounts: std::collections::BTreeMap<String, LocalAccountSource>,
    pub alert_threshold_percent: f64,
    /// Windows toast on threshold breach (ROADMAP §1). Default on.
    #[serde(default = "default_true")]
    pub alerts_toast_enabled: bool,
    /// Alert sound on breach. Default off.
    #[serde(default)]
    pub alerts_sound_enabled: bool,
    /// Selected notification sound: None = system default beep,
    /// Some("chime"|"ding"|"alert"|"pop"|"chord") = bundled sound,
    /// Some("custom:<file.wav>") = user file from the sounds folder.
    #[serde(default)]
    pub alert_sound_name: Option<String>,
    /// On-screen overlay alert on breach. Default on.
    #[serde(default = "default_true")]
    pub alerts_overlay_enabled: bool,
    /// Automatically check the GitHub releases for a newer app version
    /// (throttled to once per 24 h). Default on.
    #[serde(default = "default_true")]
    pub update_checks_enabled: bool,
    /// Unix seconds of the last update check (0 = never). Runtime state,
    /// not a portable preference.
    #[serde(default)]
    pub update_last_checked_at: i64,
    /// Latest version the user dismissed (banner/notification); that
    /// version is not re-notified. None = nothing dismissed.
    #[serde(default)]
    pub update_dismissed_version: Option<String>,
    /// Latest version already notified automatically; persisted so a
    /// restart does not re-toast the same update. Manual checks may
    /// re-notify; dismissal is separate above.
    #[serde(default)]
    pub update_notified_version: Option<String>,
    /// Newer app version found by the last successful check (if any);
    /// cleared when a check finds the app up to date.
    #[serde(default)]
    pub update_pending: Option<StoredUpdate>,
    /// Per-window-kind threshold overrides (remaining %); None = unset.
    #[serde(default)]
    pub alert_session_threshold_percent: Option<f64>,
    #[serde(default)]
    pub alert_weekly_threshold_percent: Option<f64>,
    /// Per-provider overrides keyed by vault id; absent = Global.
    #[serde(default)]
    pub provider_thresholds: HashMap<String, ProviderAlertSetting>,
    /// Show the widget bar at startup (independent surface toggle).
    #[serde(default)]
    pub widget_on_startup: bool,
    /// Show the panel at startup (independent surface toggle).
    #[serde(default)]
    pub panel_on_startup: bool,
    /// Last dragged widget position (logical px origin); None = taskbar corner.
    #[serde(default)]
    pub widget_position: Option<(i32, i32)>,
    /// Widget bar window-kind filters: show bars for session (5h),
    /// weekly and other windows. Defaults all on.
    #[serde(default = "default_true")]
    pub widget_show_session: bool,
    #[serde(default = "default_true")]
    pub widget_show_weekly: bool,
    #[serde(default = "default_true")]
    pub widget_show_other: bool,
    /// Widget background translucency (percent 0..=100; 100 = opaque).
    #[serde(default = "default_widget_opacity")]
    pub widget_bg_opacity: u64,
    /// Widget border translucency (percent 0..=100; 100 = opaque).
    #[serde(default = "default_widget_opacity")]
    pub widget_border_opacity: u64,
    /// Widget provider-icon translucency (percent 0..=100).
    #[serde(default = "default_widget_opacity")]
    pub widget_icons_opacity: u64,
    /// Widget bar-fill translucency (percent 0..=100).
    #[serde(default = "default_widget_opacity")]
    pub widget_bars_opacity: u64,
    /// Widget window stays above all other windows (PopUp kind);
    /// off = normal window the desktop can cover.
    #[serde(default)]
    pub widget_always_on_top: bool,
    /// Master widget switch: off closes the widget surface and keeps
    /// it closed (startup opens are ignored); toggling it in Settings
    /// opens/closes the surface immediately. Defaults on so existing
    /// installs, which had no such gate, keep their behavior.
    #[serde(default = "default_true")]
    pub widget_enabled: bool,
    /// Lock the widget at its current position: the window cannot be
    /// dragged (creation-time `is_movable` off, drag area removed).
    #[serde(default)]
    pub widget_position_locked: bool,
    /// Widget sits behind all normal windows ("desktop only"): it is
    /// only visible where the desktop is uncovered. Wins over
    /// `widget_always_on_top` when both flags are somehow set.
    #[serde(default)]
    pub widget_desktop_only: bool,
    /// Widget disposition layout: "classic" (bar strip, default),
    /// "rings", "minimal" (typographic column) or "donut"
    /// (concentric rings). Unknown values normalize to "classic".
    #[serde(default = "default_widget_layout")]
    pub widget_layout: String,
    /// Persistent per-install device id sent to Kimi's device-flow
    /// identity headers so logins register as this device (named
    /// OmniBar) instead of an unknown one. Generated lazily on first
    /// Kimi login; never exported with portable preferences.
    #[serde(default)]
    pub device_id: Option<String>,
}

/// Effective widget window layer, derived from the persisted flags
/// (`widget_desktop_only` wins over `widget_always_on_top`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WidgetLayer {
    #[default]
    Normal,
    AlwaysOnTop,
    DesktopOnly,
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
            low_power_enabled: false,
            refresh_adaptive_enabled: false,
            refresh_on_panel_open: true,
            reset_format: "countdown".to_string(),
            minimal_mode: false,
            bars_show_used: false,
            show_threshold_markers: true,
            show_balances: true,
            show_spend: true,
            overview_layout: "detailed".to_string(),
            multi_account_layout: "segmented".to_string(),
            overview_max_providers: 6,
            hotkey_panel_enabled: false,
            hotkey_panel_combo: DEFAULT_PANEL_HOTKEY.to_string(),
            hotkey_cycle_enabled: false,
            hotkey_cycle_combo: DEFAULT_CYCLE_HOTKEY.to_string(),
            kimi_international: false,
            provider_accounts: Vec::new(),
            local_accounts: std::collections::BTreeMap::new(),
            alert_threshold_percent: 20.0,
            alerts_toast_enabled: true,
            alerts_sound_enabled: false,
            alert_sound_name: None,
            alerts_overlay_enabled: true,
            update_checks_enabled: true,
            update_last_checked_at: 0,
            update_dismissed_version: None,
            update_notified_version: None,
            update_pending: None,
            alert_session_threshold_percent: None,
            alert_weekly_threshold_percent: None,
            provider_thresholds: HashMap::new(),
            widget_on_startup: false,
            panel_on_startup: false,
            widget_position: None,
            widget_show_session: true,
            widget_show_weekly: true,
            widget_show_other: true,
            widget_bg_opacity: 100,
            widget_border_opacity: 100,
            widget_icons_opacity: 100,
            widget_bars_opacity: 100,
            widget_always_on_top: false,
            widget_enabled: true,
            widget_position_locked: false,
            widget_desktop_only: false,
            widget_layout: "classic".to_string(),
            device_id: None,
        }
    }
}

impl AppSettings {
    /// Effective widget layer: desktop-only takes precedence over
    /// always-on-top if a hand-edited settings file sets both flags.
    pub fn widget_layer(&self) -> WidgetLayer {
        if self.widget_desktop_only {
            WidgetLayer::DesktopOnly
        } else if self.widget_always_on_top {
            WidgetLayer::AlwaysOnTop
        } else {
            WidgetLayer::Normal
        }
    }

    pub(crate) fn normalized(mut self) -> Self {
        if !matches!(self.language.as_str(), "en" | "es") {
            self.language = "en".into();
        }
        if !matches!(
            self.widget_layout.as_str(),
            "classic" | "rings" | "minimal" | "donut"
        ) {
            self.widget_layout = "classic".into();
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
        self.refresh_interval_minutes = snap_refresh_interval(self.refresh_interval_minutes);
        if !matches!(self.reset_format.as_str(), "countdown" | "clock") {
            self.reset_format = "countdown".to_string();
        }
        if !matches!(self.overview_layout.as_str(), "detailed" | "compact") {
            self.overview_layout = "detailed".to_string();
        }
        if !matches!(self.multi_account_layout.as_str(), "segmented" | "stacked") {
            self.multi_account_layout = "segmented".to_string();
        }
        self.overview_max_providers = self.overview_max_providers.clamp(1, 6);
        self.widget_bg_opacity = self.widget_bg_opacity.min(100);
        self.widget_border_opacity = self.widget_border_opacity.min(100);
        self.widget_icons_opacity = self.widget_icons_opacity.min(100);
        self.widget_bars_opacity = self.widget_bars_opacity.min(100);
        self.alert_sound_name = self.alert_sound_name.take().and_then(|n| {
            let n = n.trim().to_string();
            (!n.is_empty()).then_some(n)
        });
        self.device_id = self.device_id.take().and_then(|id| {
            let id = id.trim().to_string();
            (!id.is_empty()).then_some(id)
        });
        self.hotkey_panel_combo = canonical_hotkey_combo(&self.hotkey_panel_combo)
            .unwrap_or_else(|| DEFAULT_PANEL_HOTKEY.to_string());
        self.hotkey_cycle_combo = canonical_hotkey_combo(&self.hotkey_cycle_combo)
            .unwrap_or_else(|| DEFAULT_CYCLE_HOTKEY.to_string());
        {
            // Account registry hygiene: known providers only, unique
            // (provider, id), at most 10 accounts per provider, trimmed
            // ids/labels. Order is preserved (it is the display order).
            let known: Vec<&str> = ProviderId::all_ordered()
                .iter()
                .map(|p| p.vault_id())
                .collect();
            let mut seen: std::collections::HashSet<(String, String)> = Default::default();
            let mut counts: std::collections::HashMap<String, usize> = Default::default();
            let mut kept: Vec<AccountMeta> = Vec::new();
            for mut a in self.provider_accounts.drain(..) {
                a.provider = a.provider.trim().to_ascii_lowercase();
                let clean_id = clean_account_id(&a.id);
                a.label = a.label.take().and_then(|l| {
                    let t = l.trim().to_string();
                    if t.is_empty() {
                        None
                    } else {
                        Some(t.chars().take(MAX_ACCOUNT_LABEL_CHARS).collect())
                    }
                });
                if !known.contains(&a.provider.as_str()) {
                    continue;
                }
                let Some(id) = clean_id else {
                    continue;
                };
                a.id = id;
                if !seen.insert((a.provider.clone(), a.id.clone())) {
                    continue;
                }
                let c = counts.entry(a.provider.clone()).or_insert(0);
                if *c >= MAX_ACCOUNTS_PER_PROVIDER {
                    continue;
                }
                *c += 1;
                kept.push(a);
            }
            self.provider_accounts = kept;
        }
        {
            // Local source metadata follows the account registry: orphaned,
            // non-OpenCode or malformed entries are dropped on load/patch.
            let registered: std::collections::HashSet<(&str, &str)> = self
                .provider_accounts
                .iter()
                .map(|a| (a.provider.as_str(), a.id.as_str()))
                .collect();
            self.local_accounts.retain(|key, src| {
                let Some((vault, account_id)) = key.split_once(':') else {
                    return false;
                };
                if vault != ProviderId::OpenCode.vault_id()
                    || !registered.contains(&(vault, account_id))
                    || src.connector != "opencode"
                    || core::connectors::opencode::OpenCodeEnvironment::from_id(&src.environment)
                        .is_none()
                    || src.integration_id.trim().is_empty()
                    || src.integration_id.chars().count() > 128
                    || src.connection_id.chars().count() > 128
                    || !matches!(src.auth_method.as_str(), "" | "key" | "oauth")
                {
                    return false;
                }
                ProviderId::all_ordered()
                    .iter()
                    .any(|p| p.kind() == core::ProviderKind::Remote && p.vault_id() == src.upstream)
            });
        }
        if !self.alert_threshold_percent.is_finite() {
            self.alert_threshold_percent = 20.0;
        }
        self.alert_threshold_percent = self.alert_threshold_percent.clamp(0.0, 100.0);
        self.alert_session_threshold_percent =
            clean_threshold(self.alert_session_threshold_percent);
        self.alert_weekly_threshold_percent = clean_threshold(self.alert_weekly_threshold_percent);
        let known: Vec<&str> = ProviderId::all_ordered()
            .iter()
            .map(|p| p.vault_id())
            .collect();
        self.provider_thresholds.retain(|k, v| {
            v.custom_percent = clean_threshold(v.custom_percent);
            known.contains(&k.as_str())
        });
        self.update_last_checked_at = self.update_last_checked_at.max(0);
        self.update_dismissed_version = self.update_dismissed_version.take().and_then(|v| {
            let v = v.trim().to_string();
            (core::updates::parse_version(&v).is_some() && !v.is_empty()).then_some(v)
        });
        self.update_notified_version = self.update_notified_version.take().and_then(|v| {
            let v = v.trim().to_string();
            (core::updates::parse_version(&v).is_some() && !v.is_empty()).then_some(v)
        });
        self.update_pending = self.update_pending.take().filter(|p| {
            core::updates::parse_version(&p.version).is_some()
                && p.asset_url.starts_with("https://")
                && p.asset_size > 0
        });
        self
    }

    /// Effective auto-refresh interval in minutes (0 = Manual) given whether
    /// user activity is recent. Precedence: Manual > low-power cap (30) >
    /// adaptive (1 while active) > configured interval.
    pub fn effective_refresh_minutes(&self, recent_activity: bool) -> u64 {
        if self.refresh_interval_minutes == 0 {
            return 0;
        }
        let mut mins = self.refresh_interval_minutes;
        if self.refresh_adaptive_enabled && recent_activity {
            mins = 1;
        }
        if self.low_power_enabled {
            mins = mins.max(30);
        }
        mins
    }

    /// Accounts to resolve snapshots for, in display order: registry
    /// entries, plus the legacy implicit "default" account first when a
    /// credential exists for it but it is not registered yet.
    pub fn resolved_accounts(
        &self,
        provider: ProviderId,
        has_default_credential: bool,
    ) -> Vec<(String, Option<String>)> {
        let mut out: Vec<(String, Option<String>)> = self
            .provider_accounts
            .iter()
            .filter(|a| a.provider == provider.vault_id())
            .map(|a| (a.id.clone(), a.label.clone()))
            .collect();
        if has_default_credential && !out.iter().any(|(id, _)| id == "default") {
            out.insert(0, ("default".to_string(), None));
        }
        out
    }

    /// Whether this account is hidden from the floating widget bar.
    pub fn is_widget_hidden(&self, provider: ProviderId, account_id: &str) -> bool {
        self.provider_accounts
            .iter()
            .any(|a| a.provider == provider.vault_id() && a.id == account_id && a.widget_hidden)
    }

    /// All resolved accounts across providers, in global display order:
    /// registry order first (the user's reorder), with each provider's
    /// implicit legacy "default" (credential present but unregistered)
    /// inserted after that provider's last registered entry; providers
    /// with only an implicit default append at the end in provider
    /// order (so a fresh install keeps the alphabetical grouping).
    pub fn resolved_accounts_global(
        &self,
        has_default: &dyn Fn(ProviderId) -> bool,
    ) -> Vec<(ProviderId, String, Option<String>)> {
        let mut out: Vec<(ProviderId, String, Option<String>)> = Vec::new();
        let mut seen: std::collections::HashSet<(String, String)> = Default::default();
        for a in &self.provider_accounts {
            let Some(provider) = ProviderId::all_ordered()
                .into_iter()
                .find(|p| p.vault_id() == a.provider)
            else {
                continue;
            };
            if seen.insert((a.provider.clone(), a.id.clone())) {
                out.push((provider, a.id.clone(), a.label.clone()));
            }
        }
        for provider in ProviderId::all_ordered() {
            if !has_default(provider) {
                continue;
            }
            if !seen.insert((provider.vault_id().to_string(), "default".to_string())) {
                continue;
            }
            let idx = match out.iter().rposition(|(p, _, _)| *p == provider) {
                Some(last) => last + 1,
                None => out.len(),
            };
            out.insert(idx, (provider, "default".to_string(), None));
        }
        out
    }

    /// Build the pure evaluator config from the persisted alert fields.
    pub fn alert_config(&self) -> core::alerts::AlertConfig {
        let mut per_provider = HashMap::new();
        for (key, setting) in &self.provider_thresholds {
            let Some(provider) = ProviderId::all_ordered()
                .into_iter()
                .find(|p| p.vault_id() == key)
            else {
                continue;
            };
            let mode = if setting.disabled {
                core::alerts::ProviderThresholdMode::Off
            } else if let Some(v) = setting.custom_percent {
                core::alerts::ProviderThresholdMode::Custom(v)
            } else {
                core::alerts::ProviderThresholdMode::Global
            };
            per_provider.insert(provider, mode);
        }
        core::alerts::AlertConfig {
            global_threshold_percent: self.alert_threshold_percent,
            session_threshold_percent: self.alert_session_threshold_percent,
            weekly_threshold_percent: self.alert_weekly_threshold_percent,
            per_provider,
            reset_soon_secs: core::alerts::DEFAULT_RESET_SOON_SECS,
        }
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

/// Just the active theme id, for animation ticks that must check the
/// theme dozens of times a second without cloning all of settings.
pub fn current_theme_id(state: &AppState) -> String {
    state
        .settings
        .lock()
        .map(|s| s.theme.clone())
        .unwrap_or_default()
}

/// Current settings version (see `AppState::settings_version`).
pub fn settings_version(state: &AppState) -> u64 {
    state.settings_version.lock().map(|v| *v).unwrap_or(0)
}

fn bump_settings_version(state: &AppState) {
    if let Ok(mut v) = state.settings_version.lock() {
        *v = v.wrapping_add(1);
    }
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
    pub low_power_enabled: Option<bool>,
    pub refresh_adaptive_enabled: Option<bool>,
    pub refresh_on_panel_open: Option<bool>,
    pub reset_format: Option<String>,
    pub minimal_mode: Option<bool>,
    pub bars_show_used: Option<bool>,
    pub show_threshold_markers: Option<bool>,
    pub show_balances: Option<bool>,
    pub show_spend: Option<bool>,
    pub overview_layout: Option<String>,
    pub multi_account_layout: Option<String>,
    pub overview_max_providers: Option<u64>,
    pub hotkey_panel_enabled: Option<bool>,
    pub hotkey_panel_combo: Option<String>,
    pub hotkey_cycle_enabled: Option<bool>,
    pub hotkey_cycle_combo: Option<String>,
    pub kimi_international: Option<bool>,
    pub provider_accounts: Option<Vec<AccountMeta>>,
    pub local_accounts: Option<std::collections::BTreeMap<String, LocalAccountSource>>,
    pub alert_threshold_percent: Option<f64>,
    pub alerts_toast_enabled: Option<bool>,
    pub alerts_sound_enabled: Option<bool>,
    pub alert_sound_name: Option<Option<String>>,
    pub alerts_overlay_enabled: Option<bool>,
    pub update_checks_enabled: Option<bool>,
    pub update_last_checked_at: Option<i64>,
    pub update_dismissed_version: Option<Option<String>>,
    pub update_notified_version: Option<Option<String>>,
    pub update_pending: Option<Option<StoredUpdate>>,
    pub alert_session_threshold_percent: Option<Option<f64>>,
    pub alert_weekly_threshold_percent: Option<Option<f64>>,
    pub provider_thresholds: Option<HashMap<String, ProviderAlertSetting>>,
    pub widget_on_startup: Option<bool>,
    pub panel_on_startup: Option<bool>,
    pub widget_position: Option<Option<(i32, i32)>>,
    pub widget_show_session: Option<bool>,
    pub widget_show_weekly: Option<bool>,
    pub widget_show_other: Option<bool>,
    pub widget_bg_opacity: Option<u64>,
    pub widget_border_opacity: Option<u64>,
    pub widget_icons_opacity: Option<u64>,
    pub widget_bars_opacity: Option<u64>,
    pub widget_always_on_top: Option<bool>,
    pub widget_enabled: Option<bool>,
    pub widget_position_locked: Option<bool>,
    pub widget_desktop_only: Option<bool>,
    pub widget_layout: Option<String>,
    pub device_id: Option<Option<String>>,
}

/// Replace all settings wholesale with imported ones (portable preferences,
/// ROADMAP §9): normalized and persisted exactly like a patch update.
pub fn import_settings(state: &AppState, imported: AppSettings) -> Result<AppSettings, String> {
    let updated = imported.normalized();
    if updated == current_settings(state) {
        return Ok(updated); // no-op import: no disk write, no version bump
    }
    if let Ok(mut guard) = state.settings.lock() {
        *guard = updated.clone();
    }
    // Bump before persisting (see import_settings caller note): pollers
    // must see the change even if the disk write then fails.
    bump_settings_version(state);
    persist_settings(state, &updated)?;
    Ok(updated)
}

/// Merge-update persisted settings. Shells own side effects (events,
/// tray rebuilds).
pub fn settings_update(state: &AppState, patch: SettingsPatch) -> Result<AppSettings, String> {
    let mut updated = current_settings(state);
    let prior = updated.clone();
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
    if let Some(v) = patch.low_power_enabled {
        updated.low_power_enabled = v;
    }
    if let Some(v) = patch.refresh_adaptive_enabled {
        updated.refresh_adaptive_enabled = v;
    }
    if let Some(v) = patch.refresh_on_panel_open {
        updated.refresh_on_panel_open = v;
    }
    if let Some(v) = patch.reset_format {
        updated.reset_format = v;
    }
    if let Some(v) = patch.minimal_mode {
        updated.minimal_mode = v;
    }
    if let Some(v) = patch.bars_show_used {
        updated.bars_show_used = v;
    }
    if let Some(v) = patch.show_threshold_markers {
        updated.show_threshold_markers = v;
    }
    if let Some(v) = patch.show_balances {
        updated.show_balances = v;
    }
    if let Some(v) = patch.show_spend {
        updated.show_spend = v;
    }
    if let Some(v) = patch.overview_layout {
        updated.overview_layout = v;
    }
    if let Some(v) = patch.multi_account_layout {
        updated.multi_account_layout = v;
    }
    if let Some(v) = patch.overview_max_providers {
        updated.overview_max_providers = v;
    }
    if let Some(v) = patch.hotkey_panel_enabled {
        updated.hotkey_panel_enabled = v;
    }
    if let Some(v) = patch.hotkey_panel_combo {
        updated.hotkey_panel_combo = v;
    }
    if let Some(v) = patch.hotkey_cycle_enabled {
        updated.hotkey_cycle_enabled = v;
    }
    if let Some(v) = patch.hotkey_cycle_combo {
        updated.hotkey_cycle_combo = v;
    }
    if let Some(v) = patch.kimi_international {
        updated.kimi_international = v;
    }
    if let Some(v) = patch.provider_accounts {
        updated.provider_accounts = v;
    }
    if let Some(v) = patch.local_accounts {
        updated.local_accounts = v;
    }
    if let Some(alert_threshold_percent) = patch.alert_threshold_percent {
        updated.alert_threshold_percent = alert_threshold_percent;
    }
    if let Some(v) = patch.alerts_toast_enabled {
        updated.alerts_toast_enabled = v;
    }
    if let Some(v) = patch.alerts_sound_enabled {
        updated.alerts_sound_enabled = v;
    }
    if let Some(v) = patch.alert_sound_name {
        updated.alert_sound_name = v;
    }
    if let Some(v) = patch.alerts_overlay_enabled {
        updated.alerts_overlay_enabled = v;
    }
    if let Some(v) = patch.update_checks_enabled {
        updated.update_checks_enabled = v;
    }
    if let Some(v) = patch.update_last_checked_at {
        updated.update_last_checked_at = v;
    }
    if let Some(v) = patch.update_dismissed_version {
        updated.update_dismissed_version = v;
    }
    if let Some(v) = patch.update_notified_version {
        updated.update_notified_version = v;
    }
    if let Some(v) = patch.update_pending {
        updated.update_pending = v;
    }
    if let Some(v) = patch.alert_session_threshold_percent {
        updated.alert_session_threshold_percent = v;
    }
    if let Some(v) = patch.alert_weekly_threshold_percent {
        updated.alert_weekly_threshold_percent = v;
    }
    if let Some(v) = patch.provider_thresholds {
        updated.provider_thresholds = v;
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
    if let Some(v) = patch.widget_show_session {
        updated.widget_show_session = v;
    }
    if let Some(v) = patch.widget_show_weekly {
        updated.widget_show_weekly = v;
    }
    if let Some(v) = patch.widget_show_other {
        updated.widget_show_other = v;
    }
    if let Some(v) = patch.widget_bg_opacity {
        updated.widget_bg_opacity = v;
    }
    if let Some(v) = patch.widget_border_opacity {
        updated.widget_border_opacity = v;
    }
    if let Some(v) = patch.widget_icons_opacity {
        updated.widget_icons_opacity = v;
    }
    if let Some(v) = patch.widget_bars_opacity {
        updated.widget_bars_opacity = v;
    }
    if let Some(v) = patch.widget_always_on_top {
        updated.widget_always_on_top = v;
    }
    if let Some(v) = patch.widget_enabled {
        updated.widget_enabled = v;
    }
    if let Some(v) = patch.widget_position_locked {
        updated.widget_position_locked = v;
    }
    if let Some(v) = patch.widget_desktop_only {
        updated.widget_desktop_only = v;
    }
    if let Some(v) = patch.widget_layout {
        updated.widget_layout = v;
    }
    if let Some(v) = patch.device_id {
        updated.device_id = v;
    }
    let updated = updated.normalized();
    if updated == prior {
        // Patch landed on the already-current values: skip the disk
        // write (and the version bump pollers watch).
        return Ok(updated);
    }
    if let Ok(mut guard) = state.settings.lock() {
        *guard = updated.clone();
    }
    // Bump before persisting: in-memory settings already changed, so
    // version pollers (hotkeys) must re-diff even if the disk write fails.
    bump_settings_version(state);
    persist_settings(state, &updated)?;
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn local_accounts_keep_only_valid_registered_opencode_sources() {
        let mut s = AppSettings::default();
        s.provider_accounts = vec![AccountMeta {
            provider: "opencode".into(),
            id: "acc-0123456789abcdef".into(),
            label: Some("Kimi · WSL".into()),
            widget_hidden: false,
        }];
        let valid = LocalAccountSource {
            connector: "opencode".into(),
            environment: "wsl:Ubuntu".into(),
            integration_id: "kimi-code-plan-global".into(),
            connection_id: "cred_01".into(),
            upstream: "kimi".into(),
            auth_method: "key".into(),
        };
        s.local_accounts.insert(
            local_account_key(ProviderId::OpenCode, "acc-0123456789abcdef"),
            valid.clone(),
        );
        // Orphaned account, non-local provider, bad upstream and bad distro id.
        for (key, mut src) in [
            ("opencode:acc-ffffffffffffffff".to_string(), valid.clone()),
            ("kimi:default".to_string(), valid.clone()),
            ("opencode:bad-upstream".to_string(), {
                let mut v = valid.clone();
                v.upstream = "opencode".into();
                v
            }),
            ("opencode:bad-env".to_string(), {
                let mut v = valid.clone();
                v.environment = "wsl:".into();
                v
            }),
        ] {
            if key == "opencode:bad-upstream" || key == "opencode:bad-env" {
                s.provider_accounts.push(AccountMeta {
                    provider: "opencode".into(),
                    id: key.trim_start_matches("opencode:").into(),
                    label: None,
                    widget_hidden: false,
                });
            }
            src.connector = "opencode".into();
            s.local_accounts.insert(key, src);
        }
        let n = s.normalized();
        assert_eq!(n.local_accounts.len(), 1);
        assert_eq!(
            n.local_accounts.get("opencode:acc-0123456789abcdef"),
            Some(&valid)
        );
    }

    #[test]
    fn local_accounts_legacy_parity_rejected_patch_and_removal_prune() {
        let legacy: AppSettings =
            serde_json::from_str(r#"{"language":"es","theme":"nord"}"#).unwrap();
        let legacy = legacy.normalized();
        assert!(legacy.local_accounts.is_empty());
        assert!(!serde_json::to_string(&legacy)
            .unwrap()
            .contains("local_accounts"));

        let state = crate::state::AppState::new();
        let mut s = AppSettings::default();
        s.provider_accounts.push(AccountMeta {
            provider: "opencode".into(),
            id: "acc-1".into(),
            label: Some("Kimi · WSL".into()),
            widget_hidden: false,
        });
        s.local_accounts.insert(
            "opencode:acc-1".into(),
            LocalAccountSource {
                connector: "opencode".into(),
                environment: "wsl:Ubuntu".into(),
                integration_id: "kimi-code-plan-global".into(),
                connection_id: "cred_1".into(),
                upstream: "kimi".into(),
                auth_method: "key".into(),
            },
        );
        *state.settings.lock().unwrap() = s.normalized();

        let before = serde_json::to_string(&current_settings(&state)).unwrap();
        assert_eq!(
            settings_update(
                &state,
                SettingsPatch {
                    language: Some("fr".into()),
                    ..Default::default()
                }
            )
            .unwrap_err(),
            "unsupported language: fr"
        );
        assert_eq!(
            serde_json::to_string(&current_settings(&state)).unwrap(),
            before
        );

        let mut remaining = current_settings(&state).provider_accounts;
        remaining.retain(|a| a.id != "acc-1");
        let updated = settings_update(
            &state,
            SettingsPatch {
                provider_accounts: Some(remaining),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(updated.local_accounts.is_empty());
    }

    #[test]
    fn alert_defaults_toast_and_overlay_on_sound_off() {
        let s = AppSettings::default();
        assert!(s.alerts_toast_enabled);
        assert!(s.alerts_overlay_enabled);
        assert!(!s.alerts_sound_enabled);
        assert_eq!(s.alert_session_threshold_percent, None);
        assert_eq!(s.alert_weekly_threshold_percent, None);
        assert!(s.provider_thresholds.is_empty());
    }

    #[test]
    fn legacy_settings_json_keeps_alert_defaults() {
        // Old settings.json without any alert fields must load with defaults.
        let s: AppSettings =
            serde_json::from_str(r#"{"language":"es"}"#).expect("legacy settings parse");
        let s = s.normalized();
        assert_eq!(s.language, "es");
        assert!(s.alerts_toast_enabled);
        assert!(s.alerts_overlay_enabled);
        assert!(!s.alerts_sound_enabled);
    }

    #[test]
    fn legacy_settings_update_defaults() {
        let s = serde_json::from_str::<AppSettings>(r#"{"language":"es"}"#)
            .expect("legacy settings parse")
            .normalized();
        assert!(s.update_checks_enabled);
        assert_eq!(s.update_last_checked_at, 0);
        assert_eq!(s.update_dismissed_version, None);
        assert_eq!(s.update_notified_version, None);
        assert_eq!(s.update_pending, None);
    }

    #[test]
    fn pending_update_survives_normalization_only_when_usable() {
        let valid = StoredUpdate {
            version: "2.0.0".to_string(),
            tag: "v2.0.0".to_string(),
            html_url: String::new(),
            asset_url: "https://github.com/KaizenSoftwareEC/omnibar/releases/download/v2.0.0/OmniBar-Setup.exe".to_string(),
            asset_name: "OmniBar-Setup.exe".to_string(),
            asset_size: 10,
            asset_sha256: None,
        };
        let mut s = AppSettings::default();
        s.update_pending = Some(valid.clone());
        assert_eq!(s.normalized().update_pending, Some(valid.clone()));
        let mut bad = valid.clone();
        bad.asset_url = "http://example.invalid/x.exe".to_string();
        let mut s = AppSettings::default();
        s.update_pending = Some(bad);
        assert_eq!(s.normalized().update_pending, None);
    }

    #[test]
    fn patch_toggles_and_per_window_thresholds_set_and_clear() {
        let state = AppState::new();
        let updated = settings_update(
            &state,
            SettingsPatch {
                alerts_toast_enabled: Some(false),
                alerts_sound_enabled: Some(true),
                alert_session_threshold_percent: Some(Some(30.0)),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!updated.alerts_toast_enabled);
        assert!(updated.alerts_sound_enabled);
        assert_eq!(updated.alert_session_threshold_percent, Some(30.0));

        let cleared = settings_update(
            &state,
            SettingsPatch {
                alert_session_threshold_percent: Some(None),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(cleared.alert_session_threshold_percent, None);
    }

    #[test]
    fn normalization_clamps_thresholds_and_filters_providers() {
        let mut map = HashMap::new();
        map.insert(
            "claude".to_string(),
            ProviderAlertSetting {
                custom_percent: Some(150.0),
                disabled: false,
            },
        );
        map.insert(
            "bogus-provider".to_string(),
            ProviderAlertSetting {
                custom_percent: Some(10.0),
                disabled: false,
            },
        );
        let mut s = AppSettings::default();
        s.alert_session_threshold_percent = Some(250.0);
        s.alert_weekly_threshold_percent = Some(f64::NAN);
        s.provider_thresholds = map;
        let s = s.normalized();
        assert_eq!(s.alert_session_threshold_percent, Some(100.0));
        assert_eq!(s.alert_weekly_threshold_percent, None);
        assert!(!s.provider_thresholds.contains_key("bogus-provider"));
        assert_eq!(s.provider_thresholds["claude"].custom_percent, Some(100.0));
    }

    #[test]
    fn alert_config_maps_provider_modes() {
        use core::alerts::ProviderThresholdMode;
        use core::ProviderId;
        let mut s = AppSettings::default();
        s.alert_threshold_percent = 25.0;
        s.alert_session_threshold_percent = Some(30.0);
        s.provider_thresholds.insert(
            "claude".into(),
            ProviderAlertSetting {
                custom_percent: Some(10.0),
                disabled: false,
            },
        );
        s.provider_thresholds.insert(
            "kimi".into(),
            ProviderAlertSetting {
                custom_percent: None,
                disabled: true,
            },
        );
        let cfg = s.alert_config();
        assert_eq!(cfg.global_threshold_percent, 25.0);
        assert_eq!(
            cfg.per_provider.get(&ProviderId::Claude),
            Some(&ProviderThresholdMode::Custom(10.0))
        );
        assert_eq!(
            cfg.per_provider.get(&ProviderId::Kimi),
            Some(&ProviderThresholdMode::Off)
        );
        assert!(!cfg.per_provider.contains_key(&ProviderId::Codex));
    }

    #[test]
    fn settings_version_bumps_only_on_real_change() {
        let state = AppState::new();
        let v0 = settings_version(&state);
        // A real change bumps the version.
        settings_update(
            &state,
            SettingsPatch {
                refresh_interval_minutes: Some(15),
                ..Default::default()
            },
        )
        .unwrap();
        let v1 = settings_version(&state);
        assert!(v1 > v0, "change must bump version ({v0} -> {v1})");
        // Re-applying the same value is a no-op: no bump (and no disk write).
        settings_update(
            &state,
            SettingsPatch {
                refresh_interval_minutes: Some(15),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(settings_version(&state), v1);
    }

    #[test]
    fn refresh_interval_snaps_to_discrete_choices() {
        // S1: Manual/1/2/5/15/30; legacy free-form values snap to nearest
        // (ties to the smaller) so old settings.json files keep working.
        for (input, expected) in [
            (0, 0),
            (1, 1),
            (2, 2),
            (5, 5),
            (15, 15),
            (30, 30),
            (3, 2),
            (4, 5),
            (7, 5),
            (10, 5),
            (90, 30),
            (1440, 30),
            (u64::MAX, 30),
        ] {
            let mut s = AppSettings::default();
            s.refresh_interval_minutes = input;
            assert_eq!(
                s.normalized().refresh_interval_minutes,
                expected,
                "input {input}"
            );
        }
    }

    #[test]
    fn effective_refresh_precedence() {
        // Precedence: Manual (0) > low-power cap (30) > adaptive (1) > configured.
        let mut s = AppSettings::default(); // configured 5, everything off
        assert_eq!(s.effective_refresh_minutes(false), 5);
        assert_eq!(s.effective_refresh_minutes(true), 5);
        s.refresh_adaptive_enabled = true;
        assert_eq!(s.effective_refresh_minutes(true), 1);
        assert_eq!(s.effective_refresh_minutes(false), 5);
        s.low_power_enabled = true;
        assert_eq!(s.effective_refresh_minutes(true), 30);
        assert_eq!(s.effective_refresh_minutes(false), 30);
        s.refresh_interval_minutes = 0; // Manual beats adaptive and low-power
        assert_eq!(s.effective_refresh_minutes(true), 0);
        assert_eq!(s.effective_refresh_minutes(false), 0);
    }

    #[test]
    fn refresh_toggles_patch_and_legacy_defaults() {
        let s: AppSettings = serde_json::from_str::<AppSettings>(r#"{"language":"es"}"#)
            .expect("legacy settings parse")
            .normalized();
        assert!(!s.low_power_enabled);
        assert!(!s.refresh_adaptive_enabled);
        assert!(s.refresh_on_panel_open);

        let state = AppState::new();
        let updated = settings_update(
            &state,
            SettingsPatch {
                low_power_enabled: Some(true),
                refresh_adaptive_enabled: Some(true),
                refresh_on_panel_open: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(updated.low_power_enabled);
        assert!(updated.refresh_adaptive_enabled);
        assert!(!updated.refresh_on_panel_open);
    }

    #[test]
    fn display_defaults_and_legacy() {
        let s = AppSettings::default();
        assert_eq!(s.reset_format, "countdown");
        assert!(!s.minimal_mode);
        assert!(!s.bars_show_used);
        assert!(s.show_threshold_markers);
        assert!(s.show_balances);
        assert!(s.show_spend);
        assert_eq!(s.overview_layout, "detailed");
        assert_eq!(s.overview_max_providers, 6);

        let legacy: AppSettings = serde_json::from_str::<AppSettings>(r#"{"language":"es"}"#)
            .expect("legacy")
            .normalized();
        assert_eq!(legacy.reset_format, "countdown");
        assert!(legacy.show_threshold_markers && legacy.show_balances && legacy.show_spend);
        assert_eq!(legacy.overview_layout, "detailed");
        assert_eq!(legacy.overview_max_providers, 6);
    }

    #[test]
    fn device_id_defaults_none_and_roundtrips() {
        let s = AppSettings::default();
        assert_eq!(s.device_id, None);
        let mut s = AppSettings::default();
        s.device_id = Some("  ".to_string());
        assert_eq!(s.normalized().device_id, None);
        let st = crate::state::AppState::new();
        settings_update(
            &st,
            SettingsPatch {
                device_id: Some(Some("11111111-2222-3333-4444-555555555555".to_string())),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            current_settings(&st).device_id.as_deref(),
            Some("11111111-2222-3333-4444-555555555555")
        );
    }

    #[test]
    fn widget_hidden_defaults_false_and_matches() {
        let meta = |pr: &str, id: &str| AccountMeta {
            provider: pr.into(),
            id: id.into(),
            label: None,
            widget_hidden: false,
        };
        let mut s = AppSettings::default();
        assert!(!s.is_widget_hidden(ProviderId::Kimi, "default"));
        s.provider_accounts.push(AccountMeta {
            widget_hidden: true,
            ..meta("kimi", "default")
        });
        s.provider_accounts.push(meta("claude", "default"));
        let s = s.normalized();
        assert!(s.is_widget_hidden(ProviderId::Kimi, "default"));
        assert!(!s.is_widget_hidden(ProviderId::Claude, "default"));
        assert!(!s.is_widget_hidden(ProviderId::Kimi, "acc-1"));
        // Hidden accounts still resolve for snapshots (panel keeps them).
        let resolved = s.resolved_accounts(ProviderId::Kimi, true);
        assert_eq!(resolved.len(), 1);
    }

    #[test]
    fn widget_style_fields_defaults_and_clamps() {
        let s = AppSettings::default();
        assert_eq!(s.widget_icons_opacity, 100);
        assert_eq!(s.widget_bars_opacity, 100);
        assert!(!s.widget_always_on_top);
        let mut s = AppSettings::default();
        s.widget_icons_opacity = 250;
        s.widget_bars_opacity = 0;
        s.widget_always_on_top = true;
        let s = s.normalized();
        assert_eq!(s.widget_icons_opacity, 100);
        assert_eq!(s.widget_bars_opacity, 0);
        assert!(s.widget_always_on_top);
        let st = crate::state::AppState::new();
        settings_update(
            &st,
            SettingsPatch {
                widget_icons_opacity: Some(55),
                widget_bars_opacity: Some(70),
                widget_always_on_top: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        let cur = current_settings(&st);
        assert_eq!(cur.widget_icons_opacity, 55);
        assert_eq!(cur.widget_bars_opacity, 70);
        assert!(cur.widget_always_on_top);
    }

    #[test]
    fn widget_layer_and_master_toggles_default_and_patch() {
        let s = AppSettings::default();
        assert!(s.widget_enabled);
        assert!(!s.widget_position_locked);
        assert!(!s.widget_desktop_only);
        assert_eq!(s.widget_layer(), WidgetLayer::Normal);
        let st = crate::state::AppState::new();
        settings_update(
            &st,
            SettingsPatch {
                widget_enabled: Some(false),
                widget_position_locked: Some(true),
                widget_desktop_only: Some(true),
                widget_always_on_top: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        let cur = current_settings(&st);
        assert!(!cur.widget_enabled);
        assert!(cur.widget_position_locked);
        // Desktop-only wins over always-on-top when both flags are set
        // (hand-edited settings.json); the UI selector never emits both.
        assert_eq!(cur.widget_layer(), WidgetLayer::DesktopOnly);
        settings_update(
            &st,
            SettingsPatch {
                widget_desktop_only: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            current_settings(&st).widget_layer(),
            WidgetLayer::AlwaysOnTop
        );
    }

    #[test]
    fn widget_layout_defaults_normalizes_and_patches() {
        let s = AppSettings::default();
        assert_eq!(s.widget_layout, "classic");
        let mut s = AppSettings::default();
        s.widget_layout = "donut".to_string();
        assert_eq!(s.clone().normalized().widget_layout, "donut");
        s.widget_layout = "bogus".to_string();
        assert_eq!(s.clone().normalized().widget_layout, "classic");
        s.widget_layout = String::new();
        assert_eq!(s.normalized().widget_layout, "classic");
        let st = crate::state::AppState::new();
        settings_update(
            &st,
            SettingsPatch {
                widget_layout: Some("rings".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(current_settings(&st).widget_layout, "rings");
    }

    #[test]
    fn alert_sound_name_defaults_none_and_roundtrips() {
        let s = AppSettings::default();
        assert_eq!(s.alert_sound_name, None);
        let mut s = AppSettings::default();
        s.alert_sound_name = Some("  ".to_string());
        assert_eq!(s.normalized().alert_sound_name, None);
        let st = crate::state::AppState::new();
        settings_update(
            &st,
            SettingsPatch {
                alert_sound_name: Some(Some("chime".to_string())),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            current_settings(&st).alert_sound_name.as_deref(),
            Some("chime")
        );
        settings_update(
            &st,
            SettingsPatch {
                alert_sound_name: Some(None),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(current_settings(&st).alert_sound_name, None);
    }

    #[test]
    fn widget_customization_defaults_and_clamps() {
        let s = AppSettings::default();
        assert!(s.widget_show_session && s.widget_show_weekly && s.widget_show_other);
        assert_eq!(s.widget_bg_opacity, 100);
        assert_eq!(s.widget_border_opacity, 100);
        let mut s = AppSettings::default();
        s.widget_bg_opacity = 250;
        s.widget_border_opacity = 0;
        let s = s.normalized();
        assert_eq!(s.widget_bg_opacity, 100);
        assert_eq!(s.widget_border_opacity, 0);
        let st = crate::state::AppState::new();
        settings_update(
            &st,
            SettingsPatch {
                widget_show_weekly: Some(false),
                widget_bg_opacity: Some(40),
                ..Default::default()
            },
        )
        .unwrap();
        let cur = current_settings(&st);
        assert!(!cur.widget_show_weekly);
        assert!(cur.widget_show_session);
        assert_eq!(cur.widget_bg_opacity, 40);
    }

    #[test]
    fn multi_account_layout_defaults_and_normalizes() {
        let s = AppSettings::default();
        assert_eq!(s.multi_account_layout, "segmented");
        let mut s = AppSettings::default();
        s.multi_account_layout = "wide".into();
        assert_eq!(s.normalized().multi_account_layout, "segmented");
        let mut s = AppSettings::default();
        s.multi_account_layout = "stacked".into();
        assert_eq!(s.normalized().multi_account_layout, "stacked");
        let st = crate::state::AppState::new();
        settings_update(
            &st,
            SettingsPatch {
                multi_account_layout: Some("stacked".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(current_settings(&st).multi_account_layout, "stacked");
    }

    #[test]
    fn display_normalization_whitelists_and_clamps() {
        let mut s = AppSettings::default();
        s.reset_format = "bogus".into();
        s.overview_layout = "wide".into();
        s.overview_max_providers = 0;
        let s = s.normalized();
        assert_eq!(s.reset_format, "countdown");
        assert_eq!(s.overview_layout, "detailed");
        assert_eq!(s.overview_max_providers, 1);

        let mut s = AppSettings::default();
        s.reset_format = "clock".into();
        s.overview_layout = "compact".into();
        s.overview_max_providers = 99;
        let s = s.normalized();
        assert_eq!(s.reset_format, "clock");
        assert_eq!(s.overview_layout, "compact");
        assert_eq!(s.overview_max_providers, 6);
    }

    #[test]
    fn display_patch_applies_all_fields() {
        let state = AppState::new();
        let updated = settings_update(
            &state,
            SettingsPatch {
                reset_format: Some("clock".into()),
                minimal_mode: Some(true),
                bars_show_used: Some(true),
                show_threshold_markers: Some(false),
                show_balances: Some(false),
                show_spend: Some(false),
                overview_layout: Some("compact".into()),
                overview_max_providers: Some(2),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(updated.reset_format, "clock");
        assert!(updated.minimal_mode && updated.bars_show_used);
        assert!(!updated.show_threshold_markers && !updated.show_balances && !updated.show_spend);
        assert_eq!(updated.overview_layout, "compact");
        assert_eq!(updated.overview_max_providers, 2);
    }

    #[test]
    fn import_settings_replaces_and_normalizes() {
        let state = AppState::new();
        let imported: AppSettings = serde_json::from_str::<AppSettings>(
            r#"{"language":"es","refresh_interval_minutes":7,"overview_layout":"wide","hotkey_panel_enabled":true,"hotkey_panel_combo":"SHIFT+CTRL+P"}"#,
        )
        .unwrap();
        let saved = import_settings(&state, imported).unwrap();
        assert_eq!(saved.language, "es");
        assert_eq!(saved.refresh_interval_minutes, 5);
        assert_eq!(saved.overview_layout, "detailed");
        assert_eq!(saved.hotkey_panel_combo, "ctrl+shift+p");
        assert!(saved.hotkey_panel_enabled);
        assert_eq!(current_settings(&state).overview_layout, "detailed");
    }

    #[test]
    fn kimi_region_defaults_and_patch() {
        let s = AppSettings::default();
        assert!(!s.kimi_international);
        let legacy: AppSettings = serde_json::from_str::<AppSettings>(r#"{"language":"es"}"#)
            .expect("legacy")
            .normalized();
        assert!(!legacy.kimi_international);
        let state = AppState::new();
        let updated = settings_update(
            &state,
            SettingsPatch {
                kimi_international: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(updated.kimi_international);
    }

    #[test]
    fn account_registry_defaults_legacy_and_patch() {
        let s = AppSettings::default();
        assert!(s.provider_accounts.is_empty());
        let legacy: AppSettings = serde_json::from_str::<AppSettings>(r#"{"language":"es"}"#)
            .expect("legacy")
            .normalized();
        assert!(legacy.provider_accounts.is_empty());

        let state = AppState::new();
        let updated = settings_update(
            &state,
            SettingsPatch {
                provider_accounts: Some(vec![AccountMeta {
                    provider: "kimi".into(),
                    id: "acc1".into(),
                    label: Some("  Trabajo  ".into()),
                    widget_hidden: false,
                }]),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(updated.provider_accounts.len(), 1);
        assert_eq!(
            updated.provider_accounts[0].label.as_deref(),
            Some("Trabajo")
        );
    }

    #[test]
    fn account_registry_normalization_and_resolution() {
        let mut s = AppSettings::default();
        s.provider_accounts = vec![
            AccountMeta {
                provider: "bogus".into(),
                id: "x".into(),
                label: None,
                widget_hidden: false,
            },
            AccountMeta {
                provider: "kimi".into(),
                id: "acc1".into(),
                label: Some("  ".into()),
                widget_hidden: false,
            },
            AccountMeta {
                provider: "kimi".into(),
                id: "acc1".into(),
                label: Some("dup".into()),
                widget_hidden: false,
            },
            AccountMeta {
                provider: "kimi".into(),
                id: "  ".into(),
                label: None,
                widget_hidden: false,
            },
        ];
        for i in 0..12 {
            s.provider_accounts.push(AccountMeta {
                provider: "claude".into(),
                id: format!("c{i}"),
                label: None,
                widget_hidden: false,
            });
        }
        let s = s.normalized();
        let kimi: Vec<_> = s
            .provider_accounts
            .iter()
            .filter(|a| a.provider == "kimi")
            .collect();
        assert_eq!(kimi.len(), 1);
        assert_eq!(kimi[0].label, None);
        assert_eq!(
            s.provider_accounts
                .iter()
                .filter(|a| a.provider == "claude")
                .count(),
            10
        );

        let resolved = s.resolved_accounts(ProviderId::Kimi, true);
        assert_eq!(resolved[0].0, "default");
        assert_eq!(resolved[1].0, "acc1");
        let resolved = s.resolved_accounts(ProviderId::Kimi, false);
        assert_eq!(resolved.len(), 1);
        let resolved = s.resolved_accounts(ProviderId::Codex, true);
        assert_eq!(resolved, vec![("default".to_string(), None)]);
        assert!(s.resolved_accounts(ProviderId::Codex, false).is_empty());
    }

    #[test]
    fn display_partial_legacy_and_roundtrip() {
        // Verifier probe (§6): partial legacy JSON keeps present fields,
        // defaults the rest, and survives a serialize/parse round-trip.
        let s: AppSettings = serde_json::from_str::<AppSettings>(
            r#"{"language":"es","reset_format":"clock","show_balances":false,"overview_max_providers":3,"minimal_mode":true}"#,
        )
        .unwrap()
        .normalized();
        assert_eq!(s.reset_format, "clock");
        assert!(s.minimal_mode);
        assert!(!s.bars_show_used);
        assert!(s.show_threshold_markers && !s.show_balances && s.show_spend);
        assert_eq!(s.overview_layout, "detailed");
        assert_eq!(s.overview_max_providers, 3);
        let a = serde_json::to_string(&s).unwrap();
        let b: AppSettings = serde_json::from_str::<AppSettings>(&a)
            .unwrap()
            .normalized();
        assert_eq!(a, serde_json::to_string(&b).unwrap());
    }

    #[test]
    fn hotkey_defaults_and_legacy() {
        let s = AppSettings::default();
        assert!(!s.hotkey_panel_enabled && !s.hotkey_cycle_enabled);
        assert_eq!(s.hotkey_panel_combo, "ctrl+shift+k");
        assert_eq!(s.hotkey_cycle_combo, "ctrl+shift+c");

        let legacy: AppSettings = serde_json::from_str::<AppSettings>(r#"{"language":"es"}"#)
            .expect("legacy")
            .normalized();
        assert!(!legacy.hotkey_panel_enabled && !legacy.hotkey_cycle_enabled);
        assert_eq!(legacy.hotkey_panel_combo, "ctrl+shift+k");
        assert_eq!(legacy.hotkey_cycle_combo, "ctrl+shift+c");
    }

    #[test]
    fn hotkey_combo_canonicalization() {
        assert_eq!(
            canonical_hotkey_combo("shift+ctrl+K"),
            Some("ctrl+shift+k".to_string())
        );
        assert_eq!(canonical_hotkey_combo("ALT+F5"), Some("alt+f5".to_string()));
        assert_eq!(
            canonical_hotkey_combo(" ctrl + 5 "),
            Some("ctrl+5".to_string())
        );
        assert_eq!(
            canonical_hotkey_combo("ctrl+f01"),
            Some("ctrl+f1".to_string())
        );
        assert_eq!(
            canonical_hotkey_combo("shift+alt+ctrl+z"),
            Some("ctrl+alt+shift+z".to_string())
        );
        assert_eq!(canonical_hotkey_combo("ctrl+f0"), None);
        assert_eq!(canonical_hotkey_combo("Ctrl+CTRL+k"), None);
        // No modifier, unknown modifier, duplicated modifier, unknown key,
        // empty parts, and multi-char non-fn keys are all invalid.
        for bad in [
            "k",
            "meta+k",
            "ctrl+shift+shift+k",
            "ctrl+banana",
            "ctrl+",
            "",
            "ctrl+alt+k+extra",
            "ctrl+f13",
        ] {
            assert_eq!(canonical_hotkey_combo(bad), None, "input {bad:?}");
        }
    }

    #[test]
    fn hotkey_normalization_falls_back_per_slot_and_patch_applies() {
        let mut s = AppSettings::default();
        s.hotkey_panel_combo = "bogus".into();
        s.hotkey_cycle_combo = "SHIFT+ALT+C".into();
        let s = s.normalized();
        assert_eq!(s.hotkey_panel_combo, "ctrl+shift+k");
        assert_eq!(s.hotkey_cycle_combo, "alt+shift+c");

        let state = AppState::new();
        let updated = settings_update(
            &state,
            SettingsPatch {
                hotkey_panel_enabled: Some(true),
                hotkey_panel_combo: Some("ctrl+alt+p".into()),
                hotkey_cycle_enabled: Some(true),
                hotkey_cycle_combo: Some("nope".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(updated.hotkey_panel_enabled && updated.hotkey_cycle_enabled);
        assert_eq!(updated.hotkey_panel_combo, "ctrl+alt+p");
        assert_eq!(updated.hotkey_cycle_combo, "ctrl+shift+c");
    }
}

/// Probes contributed by the independent §5 verification pass: snap bounds
/// around every discrete choice, adaptive/low-power corners, legacy JSON
/// round-trip, and patch-path snapping (S1, S3, S4, S5).
#[cfg(test)]
mod refresh_verify_probe {
    use super::*;

    fn with_interval(v: u64) -> AppSettings {
        let mut s = AppSettings::default();
        s.refresh_interval_minutes = v;
        s.normalized()
    }

    #[test]
    fn probe_snap() {
        assert_eq!(REFRESH_INTERVAL_CHOICES, [0, 1, 2, 5, 15, 30]);
        for (i, e) in [
            (0, 0),
            (1, 1),
            (2, 2),
            (5, 5),
            (15, 15),
            (30, 30),
            (3, 2),
            (4, 5),
            (6, 5),
            (7, 5),
            (8, 5),
            (10, 5),
            (11, 15),
            (22, 15),
            (23, 30),
            (90, 30),
            (1440, 30),
            (u64::MAX, 30),
        ] {
            assert_eq!(with_interval(i).refresh_interval_minutes, e, "snap {i}");
        }
        assert_eq!(
            AppSettings::default().normalized().refresh_interval_minutes,
            5
        );
    }

    #[test]
    fn probe_precedence() {
        let base = AppSettings::default();
        assert_eq!(base.effective_refresh_minutes(false), 5);
        assert_eq!(base.effective_refresh_minutes(true), 5);
        let mut s = AppSettings::default();
        s.refresh_adaptive_enabled = true;
        assert_eq!(s.effective_refresh_minutes(true), 1);
        assert_eq!(s.effective_refresh_minutes(false), 5);
        s.refresh_interval_minutes = 30;
        assert_eq!(s.effective_refresh_minutes(true), 1);
        assert_eq!(s.effective_refresh_minutes(false), 30);
        let mut lp = AppSettings::default();
        lp.low_power_enabled = true;
        lp.refresh_interval_minutes = 30;
        assert_eq!(lp.effective_refresh_minutes(true), 30);
        assert_eq!(lp.effective_refresh_minutes(false), 30);
        lp.refresh_interval_minutes = 1;
        assert_eq!(lp.effective_refresh_minutes(false), 30);
        let mut m = AppSettings::default();
        m.refresh_interval_minutes = 0;
        m.low_power_enabled = true;
        m.refresh_adaptive_enabled = true;
        assert_eq!(m.effective_refresh_minutes(true), 0);
        assert_eq!(m.effective_refresh_minutes(false), 0);
        let mut b = AppSettings::default();
        b.low_power_enabled = true;
        b.refresh_adaptive_enabled = true;
        assert_eq!(b.effective_refresh_minutes(true), 30);
    }

    #[test]
    fn probe_legacy_and_patch() {
        let s: AppSettings = serde_json::from_str::<AppSettings>(r#"{"language":"es"}"#)
            .expect("legacy")
            .normalized();
        assert!(!s.low_power_enabled);
        assert!(!s.refresh_adaptive_enabled);
        assert!(s.refresh_on_panel_open);
        assert_eq!(s.refresh_interval_minutes, 5);
        let json = serde_json::to_string(&s).unwrap();
        let s2: AppSettings = serde_json::from_str::<AppSettings>(&json)
            .unwrap()
            .normalized();
        assert_eq!(s2.low_power_enabled, s.low_power_enabled);
        assert_eq!(s2.refresh_on_panel_open, s.refresh_on_panel_open);
        assert_eq!(s2.refresh_interval_minutes, 5);
        let state = AppState::new();
        let upd = settings_update(
            &state,
            SettingsPatch {
                refresh_interval_minutes: Some(7),
                low_power_enabled: Some(true),
                refresh_on_panel_open: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(upd.refresh_interval_minutes, 5);
        assert!(upd.low_power_enabled);
        assert!(!upd.refresh_on_panel_open);
        assert!(!upd.refresh_adaptive_enabled);
        let upd2 = settings_update(
            &state,
            SettingsPatch {
                refresh_interval_minutes: Some(1440),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(upd2.refresh_interval_minutes, 30);
        let upd3 = settings_update(
            &state,
            SettingsPatch {
                refresh_interval_minutes: Some(0),
                low_power_enabled: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(upd3.refresh_interval_minutes, 0);
        assert_eq!(upd3.effective_refresh_minutes(true), 0);
        let upd4 = settings_update(
            &state,
            SettingsPatch {
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(upd4.refresh_interval_minutes, 0);
        assert!(upd4.low_power_enabled);
    }

    #[test]
    #[test]
    fn resolved_accounts_global_interleaves_registry_and_implicit_defaults() {
        let meta = |pr: &str, id: &str, l: Option<&str>| AccountMeta {
            provider: pr.into(),
            id: id.into(),
            label: l.map(str::to_string),
            widget_hidden: false,
        };
        let s = AppSettings {
            provider_accounts: vec![
                meta("kimi", "acc-1", None),
                meta("antigravity", "acc-2", Some("B")),
            ],
            ..Default::default()
        };
        // Implicit defaults: kimi has none registered (has_default true) ->
        // inserted after kimi's last entry; claude has none at all ->
        // alphabetical position by provider display name.
        let out =
            s.resolved_accounts_global(&|p| matches!(p, ProviderId::Kimi | ProviderId::Claude));
        let keys: Vec<(String, String)> = out
            .iter()
            .map(|(p, id, _)| (p.vault_id().to_string(), id.clone()))
            .collect();
        assert_eq!(
            keys,
            vec![
                ("kimi".to_string(), "acc-1".to_string()),
                ("kimi".to_string(), "default".to_string()),
                ("antigravity".to_string(), "acc-2".to_string()),
                ("claude".to_string(), "default".to_string()),
            ]
        );
    }

    #[test]
    fn registry_rejects_separator_account_ids() {
        // Ids are interpolated into vault entry names ("{id}:refresh")
        // and CSV export filenames, so separators must never survive
        // normalization from an imported/hand-edited settings file.
        let meta = |id: &str| AccountMeta {
            provider: "kimi".to_string(),
            id: id.to_string(),
            label: None,
            widget_hidden: false,
        };
        let s = AppSettings {
            provider_accounts: vec![
                meta("acc:refresh"),
                meta("a/b"),
                meta("a\\b"),
                meta("ok-1"),
                meta("default"),
                meta("acc_2"),
            ],
            ..Default::default()
        };
        let s = s.normalized();
        let ids: Vec<&str> = s.provider_accounts.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, vec!["ok-1", "default", "acc_2"]);
    }

    fn registry_normalization_and_patch_replace() {
        let meta = |pr: &str, id: &str, l: Option<&str>| AccountMeta {
            provider: pr.into(),
            id: id.into(),
            label: l.map(str::to_string),
            widget_hidden: false,
        };
        let mut v: Vec<AccountMeta> = (1..=12)
            .map(|i| meta("KIMI", &format!("a{i:02}"), Some("  ")))
            .collect();
        v.push(meta("kimi", "a02", Some("dup")));
        v.push(meta("bogus", "x1", None));
        v.push(meta("kimi", "   ", None));
        v.push(meta("kimi", &"y".repeat(65), None));
        let s = AppSettings {
            provider_accounts: v,
            ..Default::default()
        };
        let s = s.normalized();
        let ids: Vec<&str> = s.provider_accounts.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["a01", "a02", "a03", "a04", "a05", "a06", "a07", "a08", "a09", "a10"]
        );
        assert_eq!(s.provider_accounts[0].label, None);
        assert_eq!(s.provider_accounts[0].provider, "kimi");
        let st = crate::state::AppState::new();
        settings_update(
            &st,
            SettingsPatch {
                provider_accounts: Some(vec![meta("claude", "acc-1", None)]),
                ..Default::default()
            },
        )
        .unwrap();
        settings_update(
            &st,
            SettingsPatch {
                provider_accounts: Some(vec![]),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(current_settings(&st).provider_accounts.is_empty());
    }
}
