//! GPUI Settings window: sidebar sections Proveedores /
//! Apariencia / General over the shared `service`.
//!
//! - Providers: only configured providers listed; adding one picks a
//!   single provider, then its form (paste key OR browser/device login
//!   via the service flows moved in T9). Secrets are write-only here.
//! - Appearance: theme preview cards (core 7 carry their real tokens;
//!   animated/popular apply live once T11 paints them) + OS font lists.
//! - General: language (ES/EN from the shared locales), refresh
//!   interval, alert threshold, per-surface startup toggles.

use crate::i18n::Locales;
use core::{configured_panel_snapshots, ProviderId, ProviderKind, ProviderSnapshot, SecretStore};
use gpui::{
    div, px, rgb, App, AppContext, Context, Div, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Stateful, StatefulInteractiveElement, Styled, Window,
    WindowControlArea,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputState};
use gpui_component::searchable_list::SearchableVec;
use gpui_component::select::{Select, SelectEvent, SelectState};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use gpui_component::IndexPath;
use service::{
    account_slot_available, auth_login_status, cancel_login, complete_claude_login,
    compute_snapshots, current_settings, import_settings, list_fonts, settings_update,
    start_antigravity_login, start_claude_login, start_codex_login, start_kimi_login,
    store_tokens_for, AccountMeta, AppSettings, AppState, ProviderAlertSetting, SettingsPatch,
    MAX_ACCOUNTS_PER_PROVIDER,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// Core Gentle Shell themes with their real `themes.css` tokens
/// (bg, surface, text, accent) for preview cards. T11 generalizes this
/// to every theme token block.
const CORE_LABELS: [(&str, &str); 7] = [
    ("clay", "Clay"),
    ("clay-light", "Clay Light"),
    ("gentle", "Gentle"),
    ("gentleman-cute", "Gentleman Cute"),
    ("gentleman-sexy", "Gentleman Sexy"),
    ("studio", "Studio"),
    ("studio-light", "Studio Light"),
];
const ANIMATED_THEMES: &[&str] = &[
    "aurora",
    "cloud-drift",
    "context-rain",
    "egdev-pulso",
    "fireflies",
    "heavy-rain-forest",
    "honu-lagoon",
    "jellyfish",
    "koi-pond",
    "lantern-night",
    "moonlit",
    "neon-rain",
    "panda",
    "petals",
    "rosefall",
    "rosefall-pink",
    "sakura-dusk",
    "snow-cabin",
    "star-voyage",
    "tube-amp",
];
const POPULAR_THEMES: &[&str] = &[
    "oled-black",
    "dracula",
    "nord",
    "tokyo-night",
    "catppuccin-mocha",
    "catppuccin-macchiato",
    "gruvbox-dark",
    "one-dark",
    "solarized-dark",
    "rose-pine",
    "kanagawa",
    "everforest",
    "monokai",
    "ayu-dark",
    "night-owl",
    "github-dark",
    "material",
    "synthwave-84",
    "github-light",
    "catppuccin-latte",
];

/// Sidebar categories: each expands to its sub-pages (accordion).
#[derive(Clone, Copy, PartialEq)]
enum Category {
    Providers,
    Appearance,
    Widget,
    General,
}

impl Category {
    fn label_key(self) -> &'static str {
        match self {
            Category::Providers => "settings.tabAccounts",
            Category::Appearance => "settings.tabAppearance",
            Category::Widget => "settings.tabWidget",
            Category::General => "settings.tabGeneral",
        }
    }
    fn icon(self) -> crate::panel::MaterialIcon {
        match self {
            Category::Providers => crate::panel::MaterialIcon::Accounts,
            Category::Appearance => crate::panel::MaterialIcon::Palette,
            Category::Widget => crate::panel::MaterialIcon::Widgets,
            Category::General => crate::panel::MaterialIcon::Settings,
        }
    }
    fn pages(self) -> &'static [Page] {
        match self {
            Category::Providers => &[Page::ProvidersAccounts],
            Category::Appearance => &[
                Page::AppearanceThemes,
                Page::AppearanceFonts,
                Page::AppearancePanel,
            ],
            Category::Widget => &[Page::WidgetStyle, Page::WidgetFunction],
            Category::General => &[
                Page::GeneralStartup,
                Page::GeneralRefresh,
                Page::GeneralAlerts,
                Page::GeneralKeys,
                Page::GeneralData,
                Page::GeneralUpdates,
            ],
        }
    }
}

/// Settings sub-pages, grouped under `Category` in the sidebar tree.
#[derive(Clone, Copy, PartialEq)]
enum Page {
    ProvidersAccounts,
    AppearanceThemes,
    AppearanceFonts,
    AppearancePanel,
    GeneralStartup,
    GeneralRefresh,
    GeneralAlerts,
    GeneralKeys,
    GeneralData,
    GeneralUpdates,
    WidgetStyle,
    WidgetFunction,
}

impl Page {
    fn category(self) -> Category {
        match self {
            Page::ProvidersAccounts => Category::Providers,
            Page::AppearanceThemes | Page::AppearanceFonts | Page::AppearancePanel => {
                Category::Appearance
            }
            Page::WidgetStyle | Page::WidgetFunction => Category::Widget,
            Page::GeneralStartup
            | Page::GeneralRefresh
            | Page::GeneralAlerts
            | Page::GeneralKeys
            | Page::GeneralData
            | Page::GeneralUpdates => Category::General,
        }
    }
    fn label_key(self) -> &'static str {
        match self {
            Page::ProvidersAccounts => "settings.navAccounts",
            Page::AppearanceThemes => "settings.appearanceThemes",
            Page::AppearanceFonts => "settings.appearanceFonts",
            Page::AppearancePanel => "settings.panelDisplay",
            Page::GeneralStartup => "settings.navStartup",
            Page::GeneralRefresh => "settings.navRefresh",
            Page::GeneralAlerts => "settings.navAlerts",
            Page::GeneralKeys => "settings.shortcuts",
            Page::GeneralData => "settings.navData",
            Page::GeneralUpdates => "settings.navUpdates",
            Page::WidgetStyle => "settings.navWidgetStyle",
            Page::WidgetFunction => "settings.navWidgetFunction",
        }
    }
    fn description_key(self) -> &'static str {
        match self {
            Page::ProvidersAccounts => "settings.descAccounts",
            Page::AppearanceThemes => "settings.descThemes",
            Page::AppearanceFonts => "settings.descFonts",
            Page::AppearancePanel => "settings.descPanel",
            Page::GeneralStartup => "settings.descStartup",
            Page::GeneralRefresh => "settings.descRefresh",
            Page::GeneralAlerts => "settings.descAlerts",
            Page::GeneralKeys => "settings.descKeys",
            Page::GeneralData => "settings.descData",
            Page::GeneralUpdates => "settings.descUpdates",
            Page::WidgetStyle => "settings.descWidgetStyle",
            Page::WidgetFunction => "settings.descWidgetFunction",
        }
    }
}

type FontSelectState = SelectState<SearchableVec<appearance::FontItem>>;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum HotkeySlot {
    Panel,
    Cycle,
}

pub struct SettingsView {
    shell: Arc<crate::shell::Shell>,
    state: Arc<AppState>,
    locales: Locales,
    lang: String,
    page: Page,
    expanded: Option<Category>,
    search: Entity<InputState>,
    snapshots: Vec<ProviderSnapshot>,
    fonts: Vec<String>,
    ui_font_select: Entity<FontSelectState>,
    mono_font_select: Entity<FontSelectState>,
    weight_select: Entity<SelectState<SearchableVec<String>>>,
    style_select: Entity<SelectState<SearchableVec<String>>>,
    widget_bg_slider: Entity<SliderState>,
    widget_border_slider: Entity<SliderState>,
    widget_icons_slider: Entity<SliderState>,
    widget_bars_slider: Entity<SliderState>,
    content_scroll: gpui::ScrollHandle,
    /// Sub-page last rendered, to reset scroll on navigation.
    page_seen: Option<Page>,
    /// Last (width, height, maximized) the rounded Win32 region was
    /// applied for, so render reapplies it only on actual changes.
    region_key: Option<(f32, f32, bool)>,
    selected: Option<ProviderId>,
    secret: Entity<InputState>,
    claude_code: Entity<InputState>,
    threshold: Entity<InputState>,
    session_threshold: Entity<InputState>,
    weekly_threshold: Entity<InputState>,
    /// Per-provider custom alert threshold inputs (Providers pane).
    provider_threshold_inputs: HashMap<ProviderId, Entity<InputState>>,
    message: Option<String>,
    login_status: Option<String>,
    kimi_code: Option<String>,
    autostart_on: bool,
    focus_handle: gpui::FocusHandle,
    capturing_hotkey: Option<HotkeySlot>,
    /// Target account for the open add/login form (None = legacy "default").
    login_account: Option<String>,
    /// Account awaiting remove confirmation.
    confirming_remove: Option<(ProviderId, String)>,
    /// Local OpenCode detection/import state (Add Provider modal).
    opencode_scanning: bool,
    opencode_importing: bool,
    opencode_rows: Option<Vec<service::OpenCodeDiscoveredAccount>>,
    /// Modal overlay currently open, if any.
    modal: Option<ModalKind>,
    modal_scroll: gpui::ScrollHandle,
    rename_input: Entity<InputState>,
    account_label_input: Entity<InputState>,
}
pub mod appearance;
pub mod general;
pub mod providers;

/// Modal overlay shown over the settings body (reset confirmation,
/// add-account form, per-account configuration). Only one at a time;
/// backdrop click, the close icon or Esc dismisses it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ModalKind {
    Reset,
    AddAccount,
    ConfigureAccount(ProviderId, String),
}

/// How a caller means its label argument when registering an account:
/// form saves preserve an existing label when the field is blank, an
/// explicit rename (even to empty) always applies. Named variants keep
/// the call sites self-documenting instead of bare booleans.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum LabelUpdate {
    Preserve,
    Set(Option<String>),
}

impl LabelUpdate {
    /// Login/save form semantics: a typed label replaces, blank preserves.
    fn from_form(label: Option<String>) -> Self {
        match label {
            Some(l) => LabelUpdate::Set(Some(l)),
            None => LabelUpdate::Preserve,
        }
    }
}

impl SettingsView {
    /// Tokens of the currently active theme — every control styles itself
    /// from these, never from fixed colors.
    fn tokens(&self) -> crate::themes::ThemeTokens {
        crate::themes::theme_tokens(&current_settings(&self.state).theme)
    }

    pub fn new(
        shell: Arc<crate::shell::Shell>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = shell.service.clone();
        let locales = Locales::load();
        let settings = current_settings(&state);
        let lang = settings.language.clone();
        let search = cx
            .new(|cx| InputState::new(window, cx).placeholder(locales.t(&lang, "settings.search")));
        let secret = cx.new(|cx| {
            let mut state = InputState::new(window, cx)
                .placeholder(locales.t(&lang, "settings.placeholderEmpty"));
            state.set_masked(true, window, cx);
            state
        });
        let claude_code = cx.new(|cx| InputState::new(window, cx));
        let rename_input = cx.new(|cx| InputState::new(window, cx));
        let account_label_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(locales.t(&lang, "settings.accountLabel"))
        });
        let threshold = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.alert_threshold_percent.to_string())
        });
        let session_threshold = cx.new(|cx| {
            InputState::new(window, cx).default_value(
                settings
                    .alert_session_threshold_percent
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
            )
        });
        let weekly_threshold = cx.new(|cx| {
            InputState::new(window, cx).default_value(
                settings
                    .alert_weekly_threshold_percent
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
            )
        });
        let provider_threshold_inputs: HashMap<ProviderId, Entity<InputState>> =
            ProviderId::all_ordered()
                .into_iter()
                .map(|p| {
                    let seeded = settings
                        .provider_thresholds
                        .get(p.vault_id())
                        .and_then(|s| s.custom_percent)
                        .map(|v| v.to_string())
                        .unwrap_or_default();
                    (
                        p,
                        cx.new(|cx| InputState::new(window, cx).default_value(seeded)),
                    )
                })
                .collect();
        let ui_font_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(Vec::<appearance::FontItem>::new()),
                None,
                window,
                cx,
            )
            .searchable(true)
        });
        cx.subscribe(&ui_font_select, |this, _state, event, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                this.apply(
                    SettingsPatch {
                        font: Some(value.clone()),
                        ..Default::default()
                    },
                    cx,
                );
            }
        })
        .detach();
        let mono_font_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(Vec::<appearance::FontItem>::new()),
                None,
                window,
                cx,
            )
            .searchable(true)
        });
        cx.subscribe(&mono_font_select, |this, _state, event, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                this.apply(
                    SettingsPatch {
                        mono_font: Some(value.clone()),
                        ..Default::default()
                    },
                    cx,
                );
            }
        })
        .detach();
        let weight_items: Vec<String> = [
            "Light 300",
            "Regular 400",
            "Medium 500",
            "Semibold 600",
            "Bold 700",
            "Extrabold 800",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let weight_ix = weight_items
            .iter()
            .position(|l| {
                l.rsplit(' ').next().and_then(|n| n.parse::<u16>().ok())
                    == Some(settings.font_weight)
            })
            .unwrap_or(1);
        let weight_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(weight_items),
                Some(IndexPath::new(weight_ix)),
                window,
                cx,
            )
        });
        cx.subscribe(&weight_select, |this, _state, event, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                if let Some(weight) = value.rsplit(' ').next().and_then(|n| n.parse::<u16>().ok()) {
                    this.apply(
                        SettingsPatch {
                            font_weight: Some(weight),
                            ..Default::default()
                        },
                        cx,
                    );
                }
            }
        })
        .detach();
        let style_ix = if settings.font_style == "italic" {
            1
        } else {
            0
        };
        let style_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(vec!["Normal".to_string(), "Italic".to_string()]),
                Some(IndexPath::new(style_ix)),
                window,
                cx,
            )
        });
        cx.subscribe(&style_select, |this, _state, event, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                this.apply(
                    SettingsPatch {
                        font_style: Some(value.to_lowercase()),
                        ..Default::default()
                    },
                    cx,
                );
            }
        })
        .detach();
        let pct_slider =
            |cx: &mut Context<Self>,
             initial: u64,
             apply: fn(&mut SettingsView, u64, &mut Context<Self>)| {
                let state = cx.new(|_| SliderState::new().default_value(initial as f32));
                cx.subscribe(&state, move |this, _state, event, cx| {
                    if let SliderEvent::Release(value) = event {
                        let v = value.end().round().clamp(0.0, 100.0) as u64;
                        apply(this, v, cx);
                    }
                })
                .detach();
                state
            };
        let widget_bg_slider = pct_slider(cx, settings.widget_bg_opacity, |this, v, cx| {
            this.apply(
                SettingsPatch {
                    widget_bg_opacity: Some(v),
                    ..Default::default()
                },
                cx,
            );
        });
        let widget_border_slider = pct_slider(cx, settings.widget_border_opacity, |this, v, cx| {
            this.apply(
                SettingsPatch {
                    widget_border_opacity: Some(v),
                    ..Default::default()
                },
                cx,
            );
        });
        let widget_icons_slider = pct_slider(cx, settings.widget_icons_opacity, |this, v, cx| {
            this.apply(
                SettingsPatch {
                    widget_icons_opacity: Some(v),
                    ..Default::default()
                },
                cx,
            );
        });
        let widget_bars_slider = pct_slider(cx, settings.widget_bars_opacity, |this, v, cx| {
            this.apply(
                SettingsPatch {
                    widget_bars_opacity: Some(v),
                    ..Default::default()
                },
                cx,
            );
        });
        Self {
            shell,
            state,
            locales,
            lang,
            page: Page::ProvidersAccounts,
            expanded: Some(Category::Providers),
            search,
            snapshots: Vec::new(),
            // Loaded in the background by settings_entity: spawning
            // reg.exe here blocked the window's first frame.
            fonts: Vec::new(),
            ui_font_select,
            mono_font_select,
            weight_select,
            style_select,
            widget_bg_slider,
            widget_border_slider,
            widget_icons_slider,
            widget_bars_slider,
            content_scroll: gpui::ScrollHandle::new(),
            page_seen: None,
            region_key: None,
            selected: None,
            secret,
            claude_code,
            threshold,
            session_threshold,
            weekly_threshold,
            provider_threshold_inputs,
            message: None,
            login_status: None,
            kimi_code: None,
            autostart_on: crate::autostart::is_enabled(),
            focus_handle: cx.focus_handle(),
            capturing_hotkey: None,
            login_account: None,
            confirming_remove: None,
            opencode_scanning: false,
            opencode_importing: false,
            opencode_rows: None,
            modal: None,
            modal_scroll: gpui::ScrollHandle::new(),
            rename_input,
            account_label_input,
        }
    }

    /// Account id the open form should write to ("default" normally).
    fn form_account(&self) -> String {
        self.login_account
            .clone()
            .unwrap_or_else(|| "default".to_string())
    }

    /// Label typed in the add-account form, if any.
    fn form_label(&self, cx: &mut Context<Self>) -> Option<String> {
        let v = self.account_label_input.read(cx).value().trim().to_string();
        if v.is_empty() {
            None
        } else {
            Some(v)
        }
    }

    /// Persist registry metadata for an account after a successful
    /// login/save. Legacy "default" is only registered when labeled.
    fn register_account(
        &mut self,
        provider: ProviderId,
        account_id: &str,
        label: LabelUpdate,
        cx: &mut Context<Self>,
    ) {
        let mut accounts = current_settings(&self.state).provider_accounts;
        let vault = provider.vault_id().to_string();
        if let Some(meta) = accounts
            .iter_mut()
            .find(|a| a.provider == vault && a.id == account_id)
        {
            if let LabelUpdate::Set(new_label) = label {
                meta.label = new_label;
            }
        } else {
            let new_label = match label {
                LabelUpdate::Set(l) => l,
                LabelUpdate::Preserve => None,
            };
            // Legacy "default" is implicit: register it only when the
            // caller actually sets a label; other accounts always land
            // in the registry so resolution can see them.
            if account_id == "default" && new_label.is_none() {
                return;
            }
            accounts.push(AccountMeta {
                provider: vault,
                id: account_id.to_string(),
                label: new_label,
                widget_hidden: false,
            });
        }
        self.apply(
            SettingsPatch {
                provider_accounts: Some(accounts),
                ..Default::default()
            },
            cx,
        );
    }

    /// Deep-link target for the panel pager "+" page: land on the
    /// Providers section with the add-account picker expanded.
    pub(crate) fn open_add_account(&mut self, cx: &mut Context<Self>) {
        self.page = Page::ProvidersAccounts;
        self.expanded = Some(Category::Providers);
        self.modal = Some(ModalKind::AddAccount);
        cx.notify();
    }

    fn t(&self, key: &str) -> String {
        self.locales.t(&self.lang, key)
    }

    fn detail_text(&self, snap: &ProviderSnapshot) -> String {
        match (&snap.plan, &snap.detail) {
            (Some(plan), _) => plan.clone(),
            (None, Some(detail)) if detail.starts_with("detail.") => self.t(detail),
            (None, Some(detail)) => detail.clone(),
            (None, None) => String::new(),
        }
    }

    fn apply(&mut self, patch: SettingsPatch, cx: &mut Context<Self>) {
        tracing::debug!(
            theme = ?patch.theme,
            language = ?patch.language,
            font = ?patch.font,
            mono_font = ?patch.mono_font,
            refresh_interval_minutes = patch.refresh_interval_minutes,
            alert_threshold_percent = patch.alert_threshold_percent,
            widget_on_startup = patch.widget_on_startup,
            panel_on_startup = patch.panel_on_startup,
            "settings apply"
        );
        let old_lang = self.lang.clone();
        let layer_patch =
            patch.widget_always_on_top.is_some() || patch.widget_desktop_only.is_some();
        let layout_patch = patch.widget_layout.is_some();
        let enabled_patch = patch.widget_enabled.is_some();
        match settings_update(&self.state, patch) {
            Ok(updated) => {
                let lang_changed = updated.language != old_lang;
                self.lang = updated.language.clone();
                if lang_changed {
                    crate::tray::refresh_tray();
                }
                // Kit controls follow the global kit theme: re-apply it so
                // inputs/buttons/selects repaint with the active theme.
                let tokens = crate::themes::theme_tokens(&updated.theme);
                crate::themes::apply_kit_theme(cx, &tokens, &updated);
                // Other surfaces render from the same settings but have no
                // reason to repaint on their own: without this the widget
                // (no tick, no canvas) stays stale until hover/refresh,
                // and rapid theme switches leave surfaces desynced.
                crate::shell::repaint_surfaces(cx, &self.shell);
                if enabled_patch {
                    // Master switch acts immediately.
                    if updated.widget_enabled {
                        crate::shell::open_widget(cx, &self.shell);
                    } else {
                        crate::shell::close_widget(cx, &self.shell);
                    }
                }
                // Lock and layer changes never recreate the widget
                // window: lock is live via render/watcher, layer
                // applies live via Win32 z-order on the existing HWND.
                // Layout changes recreate once at the estimated size
                // (the old window keeps showing the old layout until
                // replaced, so sizes never mix); the auto-fit watcher
                // corrects any residual diff to the measured size.
                if layer_patch {
                    crate::shell::apply_widget_layer(cx, &self.shell);
                }
                if layout_patch {
                    crate::shell::recreate_widget_estimate(cx, &self.shell);
                }
                if layer_patch || layout_patch {
                    Self::spawn_refresh(self.state.clone(), cx);
                }
            }
            Err(_) => self.message = Some(self.t("settings.configFailed")),
        }
        cx.notify();
    }

    pub fn spawn_refresh(state: Arc<AppState>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let snaps = cx
                .background_executor()
                .spawn(async move { crate::tokio_runtime().block_on(compute_snapshots(&state)) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.snapshots = snaps;
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh(&self, cx: &mut Context<Self>) {
        Self::spawn_refresh(self.state.clone(), cx);
    }

    /// Modal overlay for the current ModalKind, painted over the whole
    /// settings body (backdrop click, close icon or Esc dismisses).
    fn modal_overlay(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let t = self.tokens();
        let (title, body): (String, Div) = match &self.modal {
            None => return None,
            Some(ModalKind::Reset) => {
                let page = self.page;
                (
                    self.t(page.label_key()),
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(div().text_base().child(self.t("settings.resetConfirm")))
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(
                                    Button::new("reset-modal-cancel")
                                        .label(self.t("auth.cancel"))
                                        .compact()
                                        .secondary()
                                        .on_click(cx.listener(|this, _e, _w, cx| {
                                            this.modal = None;
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("reset-modal-confirm")
                                        .label(self.t("settings.resetAction"))
                                        .compact()
                                        .primary()
                                        .on_click(cx.listener(move |this, _e, window, cx| {
                                            this.modal = None;
                                            this.reset_current_page(page, window, cx);
                                        })),
                                ),
                        ),
                )
            }
            Some(ModalKind::AddAccount) => {
                (self.t("settings.addProvider"), self.add_account_modal(cx))
            }
            Some(ModalKind::ConfigureAccount(provider, account_id)) => (
                self.t("settings.configureAccount"),
                self.configure_account_modal(*provider, account_id, cx)?,
            ),
        };
        Some(
            div()
                .id(SharedString::from("modal-backdrop"))
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg({
                    let mut c = rgb(0x000000);
                    c.a = 0.55;
                    c
                })
                .on_click(cx.listener(|this, _e, _w, cx| {
                    this.modal = None;
                    this.confirming_remove = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .id(SharedString::from("modal-card"))
                        .on_click(cx.listener(|_this, _event: &gpui::ClickEvent, _w, cx| {
                            cx.stop_propagation();
                        }))
                        .w(px(540.0))
                        .max_h(px(560.0))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .p_4()
                        .bg(rgb(t.surface))
                        .border_1()
                        .border_color(rgb(t.surface_edge))
                        .rounded_lg()
                        .shadow_lg()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(div().text_lg().child(title))
                                .child(
                                    div()
                                        .id(SharedString::from("modal-close"))
                                        .w_8()
                                        .h_8()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(t.bar_track)))
                                        .on_click(cx.listener(|this, _e, _w, cx| {
                                            this.modal = None;
                                            this.confirming_remove = None;
                                            cx.notify();
                                        }))
                                        .child(crate::panel::material_icon(
                                            crate::panel::MaterialIcon::Close,
                                            16.0,
                                            t.text,
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .id(SharedString::from("modal-body"))
                                .overflow_y_scroll()
                                .track_scroll(&self.modal_scroll)
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(body),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Re-sync entity-backed controls (opacity sliders, threshold
    /// inputs, font selects) from stored settings. Needed after
    /// wholesale patches (section reset, preferences import): those
    /// controls keep their own state and do not re-derive it on
    /// render, so without this they would keep showing — and would
    /// re-apply on release — the pre-reset values.
    fn sync_control_states(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = current_settings(&self.state);
        let sliders = [
            (&self.widget_bg_slider, s.widget_bg_opacity),
            (&self.widget_border_slider, s.widget_border_opacity),
            (&self.widget_icons_slider, s.widget_icons_opacity),
            (&self.widget_bars_slider, s.widget_bars_opacity),
        ];
        for (state, v) in sliders {
            state.update(cx, |st, cx| st.set_value(v as f32, window, cx));
        }
        let mut set_input = |state: &gpui::Entity<gpui_component::input::InputState>,
                             v: String,
                             cx: &mut Context<Self>| {
            state.update(cx, |st, cx| st.set_value(v, window, cx));
        };
        set_input(&self.threshold, s.alert_threshold_percent.to_string(), cx);
        set_input(
            &self.session_threshold,
            s.alert_session_threshold_percent
                .map(|v| v.to_string())
                .unwrap_or_default(),
            cx,
        );
        set_input(
            &self.weekly_threshold,
            s.alert_weekly_threshold_percent
                .map(|v| v.to_string())
                .unwrap_or_default(),
            cx,
        );
        for (provider, state) in &self.provider_threshold_inputs {
            let value = s
                .provider_thresholds
                .get(provider.vault_id())
                .and_then(|setting| setting.custom_percent)
                .map(|v| v.to_string())
                .unwrap_or_default();
            set_input(state, value, cx);
        }
        let weight_label = match s.font_weight {
            300 => "Light 300",
            500 => "Medium 500",
            600 => "Semibold 600",
            700 => "Bold 700",
            800 => "Extrabold 800",
            _ => "Regular 400",
        };
        self.weight_select.update(cx, |sel, cx| {
            sel.set_selected_value(&weight_label.to_string(), window, cx)
        });
        let style_label = if s.font_style == "italic" {
            "Italic"
        } else {
            "Normal"
        };
        self.style_select.update(cx, |sel, cx| {
            sel.set_selected_value(&style_label.to_string(), window, cx)
        });
        if !self.fonts.is_empty() {
            self.sync_font_selects(window, cx);
        }
        cx.notify();
    }

    fn start_login(&mut self, provider: ProviderId, cx: &mut Context<Self>) {
        let state = self.state.clone();
        let account = self.form_account();
        cx.spawn(async move |this, cx| {
            let st = state.clone();
            let acc = account.clone();
            let started = crate::tokio_runtime()
                .spawn(async move {
                    match provider {
                        ProviderId::Claude => start_claude_login(&st, &acc).map(|_| String::new()),
                        ProviderId::Codex => {
                            start_codex_login(&st, &acc).await.map(|_| String::new())
                        }
                        ProviderId::Antigravity => start_antigravity_login(&st, &acc)
                            .await
                            .map(|_| String::new()),
                        ProviderId::Kimi => {
                            start_kimi_login(&st, &acc).await.map(|info| info.user_code)
                        }
                        // Local providers import from on-disk tools instead
                        // of running a cloud OAuth flow (wired in T3).
                        ProviderId::OpenCode => Err("detail.loginOpenCode".to_string()),
                    }
                })
                .await;
            let kimi_code = match &started {
                Ok(Ok(code)) if !code.is_empty() => Some(code.clone()),
                _ => None,
            };
            if let Ok(Err(error)) = &started {
                let error = error.clone();
                let _ = this.update(cx, |view, cx| {
                    view.message = Some(error);
                    cx.notify();
                });
                return;
            }
            // Poll the shared pending-auth state until the flow settles.
            // Only hop to the main thread + notify when the status
            // actually changed (was: every 800 ms for the whole flow).
            let mut last_polled_status: Option<String> = None;
            loop {
                let status =
                    auth_login_status(&state, provider.vault_id().to_string(), account.clone())
                        .unwrap_or_else(|_| "none".to_string());
                let settled =
                    status == "complete" || status.starts_with("failed") || status == "none";
                let changed = last_polled_status.as_deref() != Some(status.as_str());
                last_polled_status = Some(status.clone());
                if !changed && !settled {
                    cx.background_executor()
                        .timer(Duration::from_millis(800))
                        .await;
                    continue;
                }
                let _ = this.update(cx, |view, cx| {
                    view.login_status = Some(status.clone());
                    if kimi_code.is_some() {
                        view.kimi_code = kimi_code.clone();
                    }
                    if status == "complete" {
                        let label = view.form_label(cx);
                        view.register_account(
                            provider,
                            &account,
                            LabelUpdate::from_form(label),
                            cx,
                        );
                        view.login_account = None;
                        view.message = Some(view.locales.t_repl(
                            &view.lang,
                            "settings.saved",
                            &[("provider", provider.display_name())],
                        ));
                        SettingsView::spawn_refresh(view.state.clone(), cx);
                    }
                    cx.notify();
                });
                if settled {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(800))
                    .await;
            }
        })
        .detach();
    }

    fn complete_claude(&mut self, cx: &mut Context<Self>) {
        let code = self.claude_code.read(cx).value().trim().to_string();
        if code.is_empty() {
            return;
        }
        let state = self.state.clone();
        let account = self.form_account();
        cx.spawn(async move |this, cx| {
            let account_inner = account.clone();
            let result = crate::tokio_runtime()
                .spawn(async move { complete_claude_login(&state, &account_inner, code).await })
                .await;
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(Ok(())) => {
                        let label = view.form_label(cx);
                        view.register_account(
                            ProviderId::Claude,
                            &account,
                            LabelUpdate::from_form(label),
                            cx,
                        );
                        view.login_account = None;
                        view.message = Some(view.locales.t_repl(
                            &view.lang,
                            "settings.saved",
                            &[("provider", "Claude")],
                        ));
                        SettingsView::spawn_refresh(view.state.clone(), cx);
                    }
                    _ => view.message = Some(view.t("auth.failed")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// On-demand OpenCode scan across Windows and WSL (S1). Runs only from
    /// the explicit Detect click in the Add Provider modal.
    fn detect_opencode(&mut self, cx: &mut Context<Self>) {
        if self.opencode_scanning || self.opencode_importing {
            return;
        }
        self.opencode_scanning = true;
        self.opencode_rows = None;
        self.message = None;
        cx.spawn(async move |this, cx| {
            let result = crate::tokio_runtime()
                .spawn(service::discover_opencode())
                .await;
            let _ = this.update(cx, |view, cx| {
                view.opencode_scanning = false;
                view.opencode_rows = Some(result.unwrap_or_default());
                cx.notify();
            });
        })
        .detach();
    }

    /// Import (or renew) selected OpenCode connections into the OS vault.
    /// Sends identifiers only; the service re-reads secrets itself.
    fn import_opencode(
        &mut self,
        requests: Vec<service::OpenCodeImportRequest>,
        cx: &mut Context<Self>,
    ) {
        if requests.is_empty() || self.opencode_scanning || self.opencode_importing {
            return;
        }
        self.opencode_importing = true;
        self.message = None;
        let state = self.state.clone();
        cx.spawn(async move |this, cx| {
            let result = crate::tokio_runtime()
                .spawn(async move { service::import_opencode_accounts(&state, requests).await })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.opencode_importing = false;
                match result {
                    Ok(Ok(count)) if count > 0 => {
                        view.message = Some(view.locales.t_repl(
                            &view.lang,
                            "settings.openCodeImported",
                            &[("count", &count.to_string())],
                        ));
                        view.modal = None;
                        view.selected = None;
                        view.opencode_rows = None;
                        SettingsView::spawn_refresh(view.state.clone(), cx);
                    }
                    Ok(Ok(_)) => {
                        view.message = Some(view.t("settings.openCodeImportFailed"));
                    }
                    Ok(Err(err)) => view.message = Some(err),
                    Err(_) => view.message = Some(view.t("settings.openCodeImportFailed")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_secret(&mut self, provider: ProviderId, window: &mut Window, cx: &mut Context<Self>) {
        let secret = self.secret.read(cx).value().trim().to_string();
        if secret.is_empty() {
            self.message = Some(self.t("settings.saveFailed"));
            cx.notify();
            return;
        }
        let account = self.form_account();
        let label = self.form_label(cx);
        // Refuse a new account beyond the cap before writing any secret
        // (service storage enforces the same guard for token sets).
        if !account_slot_available(&self.state, provider, &account) {
            self.message = Some(self.t("settings.saveFailed"));
            cx.notify();
            return;
        }
        // Pasted TokenSet JSON goes through the shared (split-aware) token
        // storage; anything else is a raw key stored as-is for this account.
        let stored: Result<(), String> = match serde_json::from_str::<core::auth::TokenSet>(&secret)
        {
            Ok(tokens) => store_tokens_for(&self.state, provider, &account, &tokens),
            Err(_) => self
                .state
                .store
                .set(provider, &account, &secret)
                .map_err(|e| e.to_string())
                .inspect(|()| {
                    let _ = self
                        .state
                        .store
                        .delete(provider, &format!("{account}:refresh"));
                }),
        };
        match stored {
            Ok(()) => {
                self.register_account(provider, &account, LabelUpdate::from_form(label), cx);
                self.message = Some(self.locales.t_repl(
                    &self.lang,
                    "settings.saved",
                    &[("provider", provider.display_name())],
                ));
                self.secret.update(cx, |field, cx| {
                    field.set_value("", window, cx);
                });
                self.account_label_input.update(cx, |field, cx| {
                    field.set_value("", window, cx);
                });
                self.modal = None;
                self.selected = None;
                self.login_account = None;
                self.refresh(cx);
            }
            Err(_) => self.message = Some(self.t("settings.saveFailed")),
        }
        cx.notify();
    }

    /// Show/hide one account in the floating widget bar only (panel
    /// and snapshots keep it). Materializes the implicit "default"
    /// account into the registry when hiding it.
    fn set_account_widget_hidden(
        &mut self,
        provider: ProviderId,
        account_id: &str,
        hidden: bool,
        cx: &mut Context<Self>,
    ) {
        let settings = current_settings(&self.state);
        let vault = provider.vault_id().to_string();
        let mut accounts = settings.provider_accounts.clone();
        if let Some(meta) = accounts
            .iter_mut()
            .find(|a| a.provider == vault && a.id == account_id)
        {
            meta.widget_hidden = hidden;
        } else if hidden {
            let has_default = self
                .state
                .store
                .get(provider, "default")
                .ok()
                .flatten()
                .is_some_and(|v| !v.trim().is_empty());
            let label = settings
                .resolved_accounts(provider, has_default)
                .into_iter()
                .find(|(id, _)| id == account_id)
                .and_then(|(_, label)| label);
            let insert_at = accounts
                .iter()
                .rposition(|a| a.provider == vault)
                .map(|i| i + 1)
                .unwrap_or(accounts.len());
            accounts.insert(
                insert_at,
                AccountMeta {
                    provider: vault,
                    id: account_id.to_string(),
                    label,
                    widget_hidden: true,
                },
            );
        } else {
            return;
        }
        self.apply(
            SettingsPatch {
                provider_accounts: Some(accounts),
                ..Default::default()
            },
            cx,
        );
        self.refresh(cx);
    }

    /// Move one account up/down in the global account order (across
    /// providers). Display order everywhere (panel, widget) is this
    /// registry order, so the move reflects immediately on refresh.
    /// The provider's registry entries are rewritten in the new global
    /// order, materializing implicit "default" accounts explicitly —
    /// except when a provider already sits at the 10-entry registry
    /// cap, where its implicit default stays unregistered (it resolves
    /// right after that provider's last entry either way).
    fn move_account(
        &mut self,
        provider: ProviderId,
        account_id: &str,
        dir: i32,
        cx: &mut Context<Self>,
    ) {
        let settings = current_settings(&self.state);
        let global = settings.resolved_accounts_global(&|p| {
            self.state
                .store
                .get(p, "default")
                .ok()
                .flatten()
                .is_some_and(|v| !v.trim().is_empty())
        });
        let keys: Vec<String> = global
            .iter()
            .map(|(p, id, _)| format!("{}:{id}", p.vault_id()))
            .collect();
        let key = format!("{}:{account_id}", provider.vault_id());
        let Some(new_keys) = moved_account_order(&keys, &key, dir) else {
            return;
        };
        let vaults: std::collections::HashSet<&str> = new_keys
            .iter()
            .map(|k| k.split(':').next().unwrap_or(""))
            .collect();
        let mut labels: std::collections::HashMap<(String, String), Option<String>> =
            Default::default();
        for (p, id, label) in &global {
            labels.insert((p.vault_id().to_string(), id.clone()), label.clone());
        }
        let registered: std::collections::HashSet<(String, String)> = settings
            .provider_accounts
            .iter()
            .map(|a| (a.provider.clone(), a.id.clone()))
            .collect();
        let mut counts: std::collections::HashMap<&str, usize> = Default::default();
        for k in &new_keys {
            *counts.entry(k.split(':').next().unwrap_or("")).or_insert(0) += 1;
        }
        let mut accounts = settings.provider_accounts.clone();
        let first_idx = accounts
            .iter()
            .position(|a| vaults.contains(a.provider.as_str()))
            .unwrap_or(accounts.len());
        let key_set: std::collections::HashSet<&str> =
            new_keys.iter().map(|k| k.as_str()).collect();
        accounts.retain(|a| !key_set.contains(format!("{}:{}", a.provider, a.id).as_str()));
        let insert_at = first_idx.min(accounts.len());
        let mut inserted = 0usize;
        for key in &new_keys {
            let (vault, id) = key.split_once(':').unwrap_or((key.as_str(), ""));
            let implicit_default =
                id == "default" && !registered.contains(&(vault.to_string(), id.to_string()));
            if implicit_default && counts[vault] > 10 {
                continue;
            }
            accounts.insert(
                insert_at + inserted,
                AccountMeta {
                    provider: vault.to_string(),
                    id: id.to_string(),
                    label: labels
                        .get(&(vault.to_string(), id.to_string()))
                        .cloned()
                        .unwrap_or(None),
                    widget_hidden: false,
                },
            );
            inserted += 1;
        }
        self.apply(
            SettingsPatch {
                provider_accounts: Some(accounts),
                ..Default::default()
            },
            cx,
        );
        // Instant reflection everywhere: reorder the copies the open
        // surfaces already hold (apply() above already repaints
        // panel/widget from the re-sorted shared snapshots); the
        // refresh below re-fetches authoritative data in background.
        crate::shell::order_snapshots_by_registry(&self.shell, &mut self.snapshots);
        cx.notify();
        self.refresh(cx);
    }

    /// Restore one sub-page's settings to defaults (with inline
    /// confirmation handled by the render reset row).
    fn reset_current_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let d = AppSettings::default();
        let patch = match page {
            Page::ProvidersAccounts => SettingsPatch {
                provider_accounts: Some(d.provider_accounts),
                provider_thresholds: Some(d.provider_thresholds),
                kimi_international: Some(d.kimi_international),
                ..Default::default()
            },
            Page::AppearanceThemes => SettingsPatch {
                theme: Some(d.theme),
                ..Default::default()
            },
            Page::AppearanceFonts => SettingsPatch {
                font: Some(d.font),
                mono_font: Some(d.mono_font),
                font_weight: Some(d.font_weight),
                font_style: Some(d.font_style),
                font_size: Some(d.font_size),
                mono_font_size: Some(d.mono_font_size),
                line_height: Some(d.line_height),
                ..Default::default()
            },
            Page::AppearancePanel => SettingsPatch {
                reset_format: Some(d.reset_format),
                overview_layout: Some(d.overview_layout),
                multi_account_layout: Some(d.multi_account_layout),
                overview_max_providers: Some(d.overview_max_providers),
                minimal_mode: Some(d.minimal_mode),
                bars_show_used: Some(d.bars_show_used),
                show_threshold_markers: Some(d.show_threshold_markers),
                show_balances: Some(d.show_balances),
                show_spend: Some(d.show_spend),
                ..Default::default()
            },
            Page::GeneralStartup => SettingsPatch {
                language: Some(d.language),
                panel_on_startup: Some(d.panel_on_startup),
                ..Default::default()
            },
            Page::GeneralRefresh => SettingsPatch {
                refresh_interval_minutes: Some(d.refresh_interval_minutes),
                refresh_on_panel_open: Some(d.refresh_on_panel_open),
                low_power_enabled: Some(d.low_power_enabled),
                refresh_adaptive_enabled: Some(d.refresh_adaptive_enabled),
                ..Default::default()
            },
            Page::GeneralAlerts => SettingsPatch {
                alert_threshold_percent: Some(d.alert_threshold_percent),
                alert_session_threshold_percent: Some(d.alert_session_threshold_percent),
                alert_weekly_threshold_percent: Some(d.alert_weekly_threshold_percent),
                alerts_toast_enabled: Some(d.alerts_toast_enabled),
                alerts_sound_enabled: Some(d.alerts_sound_enabled),
                alert_sound_name: Some(d.alert_sound_name),
                alerts_overlay_enabled: Some(d.alerts_overlay_enabled),
                ..Default::default()
            },
            Page::GeneralKeys => SettingsPatch {
                hotkey_panel_enabled: Some(d.hotkey_panel_enabled),
                hotkey_panel_combo: Some(d.hotkey_panel_combo),
                hotkey_cycle_enabled: Some(d.hotkey_cycle_enabled),
                hotkey_cycle_combo: Some(d.hotkey_cycle_combo),
                ..Default::default()
            },
            Page::GeneralData => SettingsPatch::default(),
            Page::GeneralUpdates => SettingsPatch {
                update_checks_enabled: Some(d.update_checks_enabled),
                update_last_checked_at: Some(d.update_last_checked_at),
                update_dismissed_version: Some(d.update_dismissed_version),
                update_notified_version: Some(d.update_notified_version),
                ..Default::default()
            },
            Page::WidgetStyle => SettingsPatch {
                widget_bg_opacity: Some(d.widget_bg_opacity),
                widget_border_opacity: Some(d.widget_border_opacity),
                widget_icons_opacity: Some(d.widget_icons_opacity),
                widget_bars_opacity: Some(d.widget_bars_opacity),
                ..Default::default()
            },
            Page::WidgetFunction => SettingsPatch {
                widget_show_session: Some(d.widget_show_session),
                widget_show_weekly: Some(d.widget_show_weekly),
                widget_show_other: Some(d.widget_show_other),
                widget_always_on_top: Some(d.widget_always_on_top),
                widget_on_startup: Some(d.widget_on_startup),
                widget_enabled: Some(d.widget_enabled),
                widget_position_locked: Some(d.widget_position_locked),
                widget_desktop_only: Some(d.widget_desktop_only),
                widget_layout: Some(d.widget_layout.clone()),
                ..Default::default()
            },
        };
        if page == Page::GeneralStartup {
            let _ = crate::autostart::set_enabled(false);
            self.autostart_on = false;
        }
        self.apply(patch, cx);
        self.sync_control_states(window, cx);
    }

    fn remove_provider(&mut self, provider: ProviderId, account_id: &str, cx: &mut Context<Self>) {
        // Verify the main vault entry is gone before dropping registry
        // state: a failed delete would otherwise resurrect the implicit
        // "default" account (or orphan the credential) on the next cycle
        // while the UI already reported success.
        if self.state.store.delete(provider, account_id).is_err() {
            self.confirming_remove = None;
            self.message = Some(self.locales.t_repl(
                &self.lang,
                "settings.removeFailed",
                &[("provider", provider.display_name())],
            ));
            cx.notify();
            return;
        }
        let _ = self
            .state
            .store
            .delete(provider, &format!("{account_id}:refresh"));
        self.confirming_remove = None;
        if self.modal
            == Some(ModalKind::ConfigureAccount(
                provider,
                account_id.to_string(),
            ))
        {
            self.modal = None;
        }
        let mut accounts = current_settings(&self.state).provider_accounts;
        accounts.retain(|a| !(a.provider == provider.vault_id() && a.id == account_id));
        self.apply(
            SettingsPatch {
                provider_accounts: Some(accounts),
                ..Default::default()
            },
            cx,
        );
        self.message = Some(self.locales.t_repl(
            &self.lang,
            "settings.removed",
            &[("provider", provider.display_name())],
        ));
        self.refresh(cx);
        cx.notify();
    }
    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let theme_info = crate::themes::theme(&current_settings(&self.state).theme);
        let t = theme_info.tokens;
        let needle = self.search.read(cx).value().trim().to_lowercase();
        let mut col = div()
            .w(px(208.0))
            .h_full()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .border_r_1()
            .border_color(rgb(t.surface_edge))
            .child(div().child(Input::new(&self.search).w_full().bg(rgb(t.bar_track))))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(t.text_dim))
                    .pt_2()
                    .child(self.t("settings.categories")),
            );
        let searching = !needle.is_empty();
        for category in [
            Category::Providers,
            Category::Appearance,
            Category::Widget,
            Category::General,
        ] {
            let cat_label = self.t(category.label_key());
            let cat_matches = !searching || cat_label.to_lowercase().contains(&needle);
            let visible_pages: Vec<Page> = category
                .pages()
                .iter()
                .copied()
                .filter(|page| {
                    cat_matches || self.t(page.label_key()).to_lowercase().contains(&needle)
                })
                .collect();
            if visible_pages.is_empty() {
                continue;
            }
            let is_expanded = searching || self.expanded == Some(category);
            let cat_active = self.page.category() == category;
            let pages = category.pages();
            let mut cat_row = div()
                .id(SharedString::from(format!(
                    "nav-cat-{}",
                    category.label_key()
                )))
                .w_full()
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _e, _w, cx| {
                    this.modal = None;
                    if !searching
                        && this.expanded == Some(category)
                        && this.page.category() == category
                    {
                        this.expanded = None;
                    } else {
                        this.expanded = Some(category);
                        this.page = pages[0];
                    }
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(crate::panel::material_icon(
                            category.icon(),
                            16.0,
                            if cat_active { t.text } else { t.text_dim },
                        ))
                        .child(div().flex_1().child(cat_label.clone()))
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(t.text_dim))
                                .child(if is_expanded { "\u{2304}" } else { "\u{203a}" }),
                        ),
                );
            // Selected category keeps its look on hover too (no
            // wash to the hover color), like the subcategory rows.
            if !cat_active {
                cat_row = cat_row.hover(|s| s.bg(rgb(t.bar_track)));
            }
            col = col.child(cat_row);
            if is_expanded {
                for page in visible_pages {
                    let active = self.page == page;
                    let sub_label = self.t(page.label_key());
                    let mut sub_row = div()
                        .id(SharedString::from(format!("nav-{}", page.label_key())))
                        .w_full()
                        .pl(px(26.0))
                        .pr_2()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .bg(rgb(if active { t.accent } else { t.surface }))
                        .on_click(cx.listener(move |this, _e, _w, cx| {
                            this.modal = None;
                            this.page = page;
                            this.expanded = Some(category);
                            cx.notify();
                        }));
                    // Hovering the selected row keeps the accent
                    // background (and its contrasting bg-colored text)
                    // instead of washing out to the hover color.
                    if !active {
                        sub_row = sub_row.hover(|s| s.bg(rgb(t.bar_track)));
                    }
                    col = col.child(
                        sub_row.child(
                            div()
                                .text_sm()
                                .text_color(rgb(if active { t.bg } else { t.text }))
                                .child(sub_label),
                        ),
                    );
                }
            }
        }
        col
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let render_started = std::time::Instant::now();
        let s = current_settings(&self.state);
        window.set_rem_size(px(s.font_size));
        // Keep the Win32 rounded region matched to this (resizable)
        // window's size; maximized windows go square like native ones.
        let region_key = (
            f32::from(window.bounds().size.width),
            f32::from(window.bounds().size.height),
            window.is_maximized(),
        );
        if self.region_key != Some(region_key) {
            self.region_key = Some(region_key);
            crate::shell::apply_rounded_region(window);
        }
        let theme_info = crate::themes::theme(&s.theme);
        let t = theme_info.tokens;
        let title_key = self.page.label_key();
        if self.page_seen != Some(self.page) {
            self.page_seen = Some(self.page);
            self.content_scroll
                .set_offset(gpui::point(px(0.0), px(0.0)));
        }
        // Title-row actions: "Agregar" (accounts page only) opens the
        // add-account modal; "Restablecer" opens the reset-confirmation
        // modal for this subcategory.
        let mut title_actions = div().flex().items_center().gap_2();
        if self.page == Page::ProvidersAccounts {
            title_actions = title_actions.child(
                Button::new("toggle-add")
                    .label(self.t("settings.add"))
                    .compact()
                    .secondary()
                    .on_click(cx.listener(|this, _e, _w, cx| {
                        this.modal = Some(ModalKind::AddAccount);
                        cx.notify();
                    })),
            );
        }
        title_actions = title_actions.child(
            Button::new("reset-page")
                .label(self.t("settings.resetAction"))
                .compact()
                .secondary()
                .on_click(cx.listener(|this, _e, _w, cx| {
                    this.modal = Some(ModalKind::Reset);
                    cx.notify();
                })),
        );
        let mut content = div()
            .id(SharedString::from("settings-content"))
            .overflow_y_scroll()
            .track_scroll(&self.content_scroll)
            .flex_1()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().text_lg().child(self.t(title_key)))
                    .child(title_actions),
            );
        content = content.child(
            div()
                .text_sm()
                .text_color(rgb(t.text_dim))
                .child(self.t(self.page.description_key())),
        );
        if self.page != Page::GeneralUpdates {
            if let Some(banner) = self.update_banner(cx) {
                content = content.child(banner);
            }
        }
        content = content.child(match self.page {
            Page::ProvidersAccounts => self.providers_pane(cx),
            Page::AppearanceThemes => self.appearance_pane(cx, false),
            Page::AppearanceFonts => self.appearance_pane(cx, true),
            Page::AppearancePanel => self.general_panel_pane(cx),
            Page::GeneralStartup => self.general_startup_pane(cx),
            Page::GeneralRefresh => self.general_refresh_pane(cx),
            Page::GeneralAlerts => self.general_alerts_pane(cx),
            Page::GeneralKeys => self.general_keys_pane(cx),
            Page::GeneralData => self.general_data_pane(cx),
            Page::GeneralUpdates => self.general_updates_pane(cx),
            Page::WidgetStyle => self.general_widget_style_pane(cx),
            Page::WidgetFunction => self.general_widget_function_pane(cx),
        });
        if let Some(message) = &self.message {
            content = content.child(
                div()
                    .text_sm()
                    .text_color(rgb(t.accent))
                    .child(message.clone()),
            );
        }
        use gpui_component::scroll::ScrollableElement;
        let content = if f32::from(self.content_scroll.max_offset().y) < 0.0 {
            content.vertical_scrollbar(&self.content_scroll)
        } else {
            content
        };
        // Painted corner radius follows the window state like native
        // Windows windows: rounded in windowed mode, square maximized.
        let corner_radius = if window.is_maximized() {
            0.0
        } else {
            crate::shell::WINDOW_RADIUS_PX
        };
        let root = div()
            .size_full()
            .flex()
            .flex_col()
            .relative()
            .rounded(px(corner_radius))
            .overflow_hidden()
            // Always opaque: the scene canvas paints over this, and any
            // pixel it leaves (or a sky-less theme) must not show through.
            .bg(rgb(t.bg))
            .border_1()
            .border_color(rgb(t.surface_edge))
            .text_color(rgb(t.text))
            .font_family(SharedString::from(crate::themes::resolve_font_family(
                &s.font, false,
            )));
        let mut root = crate::themes::styled_text(root, &s);
        if theme_info.scene.is_some() {
            root = root.child(crate::backdrop::backdrop_canvas(
                "settings",
                theme_info.clone(),
                SharedString::from(crate::themes::resolve_font_family(
                    &current_settings(&self.state).mono_font,
                    true,
                )),
            ));
        }
        // One card holds the whole body (sidebar + content) over the scene.
        let body = div().flex().flex_1().min_h_0().p_3().child(
            div()
                .flex()
                .size_full()
                .min_h_0()
                .bg({
                    let mut c = rgb(t.surface);
                    if theme_info.scene.is_some() {
                        c.a = 0.85;
                    }
                    c
                })
                .border_1()
                .border_color(rgb(t.surface_edge))
                .rounded_lg()
                .overflow_hidden()
                .child(self.sidebar(cx))
                .child(content),
        );
        let min_tip = self.t("win.minimize");
        let max_tip = self.t("win.maximize");
        let close_tip = self.t("win.close");
        let mut element = root
            .child(
                div()
                    .h(px(36.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .child(
                        div()
                            .window_control_area(WindowControlArea::Drag)
                            .text_sm()
                            .child(self.locales.t(&self.lang, "app.title")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .window_control_area(WindowControlArea::Drag),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id(SharedString::from("settings-min"))
                                    .tooltip(move |window, cx| {
                                        gpui_component::tooltip::Tooltip::new(min_tip.clone())
                                            .build(window, cx)
                                    })
                                    .w(px(28.0))
                                    .h(px(24.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(t.surface_edge)))
                                    .on_click(
                                        cx.listener(|_, _e, window, _cx| window.minimize_window()),
                                    )
                                    .child(crate::panel::material_icon(
                                        crate::panel::MaterialIcon::Minimize,
                                        16.0,
                                        t.text,
                                    )),
                            )
                            .child(
                                div()
                                    .id(SharedString::from("settings-max"))
                                    .tooltip(move |window, cx| {
                                        gpui_component::tooltip::Tooltip::new(max_tip.clone())
                                            .build(window, cx)
                                    })
                                    .w(px(28.0))
                                    .h(px(24.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(t.surface_edge)))
                                    .on_click(cx.listener(|_, _e, window, cx| {
                                        crate::shell::toggle_zoom(window);
                                        cx.notify();
                                    }))
                                    .child(crate::panel::material_icon(
                                        if window.is_maximized() {
                                            crate::panel::MaterialIcon::Restore
                                        } else {
                                            crate::panel::MaterialIcon::Maximize
                                        },
                                        13.0,
                                        t.text,
                                    )),
                            )
                            .child(
                                div()
                                    .id(SharedString::from("settings-close"))
                                    .tooltip(move |window, cx| {
                                        gpui_component::tooltip::Tooltip::new(close_tip.clone())
                                            .build(window, cx)
                                    })
                                    .w(px(28.0))
                                    .h(px(24.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(t.critical)))
                                    .on_click(
                                        cx.listener(|_, _e, window, _cx| window.remove_window()),
                                    )
                                    .child(crate::panel::material_icon(
                                        crate::panel::MaterialIcon::Close,
                                        16.0,
                                        t.text,
                                    )),
                            ),
                    ),
            )
            .child(body);
        if let Some(modal) = self.modal_overlay(cx) {
            element = element.child(modal);
        }
        tracing::debug!(
            surface = "settings",
            ms = render_started.elapsed().as_millis() as u64,
            "render done"
        );
        // Hotkey capture (ROADMAP §3): while a slot is armed, the next
        // keydown with at least one modifier becomes its combo; Esc cancels.
        element
            .track_focus(&self.focus_handle)
            .on_key_down(
                cx.listener(|this, event: &gpui::KeyDownEvent, _window, cx| {
                    let ks = &event.keystroke;
                    if (ks.key == "escape" || ks.key == "esc") && this.modal.is_some() {
                        this.modal = None;
                        this.confirming_remove = None;
                        cx.notify();
                        return;
                    }
                    let Some(slot) = this.capturing_hotkey else {
                        return;
                    };
                    if ks.key == "escape" || ks.key == "esc" {
                        this.capturing_hotkey = None;
                        cx.notify();
                        return;
                    }
                    let mut parts: Vec<&str> = Vec::new();
                    if ks.modifiers.control {
                        parts.push("ctrl");
                    }
                    if ks.modifiers.alt {
                        parts.push("alt");
                    }
                    if ks.modifiers.shift {
                        parts.push("shift");
                    }
                    if parts.is_empty() {
                        return;
                    }
                    let raw = format!("{}+{}", parts.join("+"), ks.key.to_lowercase());
                    if let Some(canon) = service::canonical_hotkey_combo(&raw) {
                        this.capturing_hotkey = None;
                        let patch = match slot {
                            HotkeySlot::Panel => SettingsPatch {
                                hotkey_panel_enabled: Some(true),
                                hotkey_panel_combo: Some(canon),
                                ..Default::default()
                            },
                            HotkeySlot::Cycle => SettingsPatch {
                                hotkey_cycle_enabled: Some(true),
                                hotkey_cycle_combo: Some(canon),
                                ..Default::default()
                            },
                        };
                        this.apply(patch, cx);
                    }
                }),
            )
    }
}

/// Account order after moving `account_id` by `dir` (+1 down, -1 up)
/// within its provider group. None when the move changes nothing
/// (unknown id, at either edge, dir 0).
pub(crate) fn moved_account_order(
    order: &[String],
    account_id: &str,
    dir: i32,
) -> Option<Vec<String>> {
    let idx = order.iter().position(|id| id == account_id)?;
    let target = (idx as i32 + dir).clamp(0, order.len() as i32 - 1) as usize;
    if target == idx {
        return None;
    }
    let mut out = order.to_vec();
    let item = out.remove(idx);
    out.insert(target, item);
    Some(out)
}

/// Generate a fresh vault account id (never "default"), collision-checked
/// against the ids already in use for the provider.
pub(crate) fn generate_account_id(existing: &[String]) -> String {
    let mut n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    loop {
        let id = format!("acc-{n:x}");
        if !existing.iter().any(|e| e == &id) {
            return id;
        }
        n = n.wrapping_add(1);
    }
}

pub(crate) fn settings_entity(
    window: &mut Window,
    cx: &mut App,
    shell: &Arc<crate::shell::Shell>,
    open_add_account: bool,
) -> gpui::Entity<SettingsView> {
    let view = cx.new(|cx| SettingsView::new(shell.clone(), window, cx));
    let focus_handle = view.read(cx).focus_handle.clone();
    window.focus(&focus_handle, cx);
    let task_state = shell.service.clone();
    let anim_state = shell.service.clone();
    let last_snapshots = shell
        .last_snapshots
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    // The window root is the kit Root wrapper, not SettingsView itself:
    // downcast to Root and reach the view through it (same pattern as
    // shell::with_inner). Downcasting to SettingsView silently gave None
    // and the font selects stayed empty forever.
    let fonts_handle = window.window_handle().downcast::<gpui_component::Root>();
    view.update(cx, |view, cx| {
        if open_add_account {
            view.modal = Some(ModalKind::AddAccount);
        }
        view.snapshots = last_snapshots;
        SettingsView::spawn_refresh(task_state, cx);
        cx.spawn(async move |_this, cx| {
            let fonts_started = std::time::Instant::now();
            let fonts = cx
                .background_executor()
                .spawn(async move { list_fonts() })
                .await;
            tracing::debug!(
                count = fonts.len(),
                ms = fonts_started.elapsed().as_millis() as u64,
                "fonts loaded"
            );
            if let Some(handle) = fonts_handle {
                let _ = handle.update(cx, |root, window, cx| {
                    if let Ok(view) = root.view().clone().downcast::<SettingsView>() {
                        view.update(cx, |view, cx| {
                            view.fonts = fonts;
                            view.sync_font_selects(window, cx);
                            cx.notify();
                        });
                    }
                });
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            // Cached scene check (see panel tick): compare the theme id
            // as a bare string; registry lookup only on change.
            let mut cached_theme: Option<String> = None;
            let mut has_scene = false;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(33))
                    .await;
                let theme_id = service::current_theme_id(&anim_state);
                if cached_theme.as_deref() != Some(theme_id.as_str()) {
                    has_scene = crate::themes::theme(&theme_id).scene.is_some();
                    cached_theme = Some(theme_id);
                }
                if this
                    .update(cx, |_view, cx| {
                        if has_scene {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break; // view dropped (window closed): stop the tick
                }
            }
        })
        .detach();
    });
    view
}
