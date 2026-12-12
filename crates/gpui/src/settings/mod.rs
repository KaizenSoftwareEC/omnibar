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
use crate::text_input::TextField;
use core::{configured_panel_snapshots, ProviderId, ProviderSnapshot, SecretStore};
use gpui::{
    div, px, rgb, App, AppContext, Context, Div, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Stateful, StatefulInteractiveElement, Styled, Window,
    WindowControlArea,
};
use service::{
    auth_login_status, cancel_login, complete_claude_login, compute_snapshots, current_settings,
    list_fonts, settings_update, start_antigravity_login, start_claude_login, start_codex_login,
    start_kimi_login, AppState, SettingsPatch,
};
use std::sync::Arc;
use std::time::Duration;

const BG: u32 = 0x06080f;
const SURFACE: u32 = 0x0d0f14;
const SURFACE_EDGE: u32 = 0x313342;
const TEXT: u32 = 0xf3f6f9;
const TEXT_DIM: u32 = 0x5c6170;
const ACCENT: u32 = 0x7fb4ca;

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

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Providers,
    Appearance,
    General,
}

pub struct SettingsView {
    state: Arc<AppState>,
    locales: Locales,
    lang: String,
    section: Section,
    search: Entity<TextField>,
    snapshots: Vec<ProviderSnapshot>,
    fonts: Vec<String>,
    adding: bool,
    selected: Option<ProviderId>,
    secret: Entity<TextField>,
    claude_code: Entity<TextField>,
    interval: Entity<TextField>,
    threshold: Entity<TextField>,
    message: Option<String>,
    login_status: Option<String>,
    kimi_code: Option<String>,
    autostart_on: bool,
}
pub mod appearance;
pub mod general;
pub mod providers;

pub(super) fn btn(
    cx: &mut Context<SettingsView>,
    id: String,
    label: String,
    primary: bool,
    f: impl Fn(&mut SettingsView, &mut Context<SettingsView>) + 'static,
) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .px_3()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .bg(rgb(if primary { ACCENT } else { 0x161d2e }))
        .hover(|s| s.bg(rgb(0x313342)))
        .on_click(cx.listener(move |this, _event, _window, cx| f(this, cx)))
        .child(
            div()
                .text_sm()
                .text_color(rgb(if primary { BG } else { TEXT }))
                .child(label),
        )
}

impl SettingsView {
    pub fn new(state: Arc<AppState>, cx: &mut Context<Self>) -> Self {
        let locales = Locales::load();
        let settings = current_settings(&state);
        let lang = settings.language.clone();
        let search = cx.new(|cx| {
            TextField::new(
                cx,
                "settings-search",
                locales.t(&lang, "settings.search"),
                String::new(),
                false,
            )
        });
        let secret = cx.new(|cx| {
            TextField::new(
                cx,
                "provider-secret",
                locales.t(&lang, "settings.placeholderEmpty"),
                String::new(),
                true,
            )
        });
        let claude_code =
            cx.new(|cx| TextField::new(cx, "claude-code", String::new(), String::new(), false));
        let interval = cx.new(|cx| {
            TextField::new(
                cx,
                "refresh-interval",
                String::new(),
                settings.refresh_interval_minutes.to_string(),
                false,
            )
        });
        let threshold = cx.new(|cx| {
            TextField::new(
                cx,
                "alert-threshold",
                String::new(),
                settings.alert_threshold_percent.to_string(),
                false,
            )
        });
        Self {
            state,
            locales,
            lang,
            section: Section::Providers,
            search,
            snapshots: Vec::new(),
            fonts: list_fonts(),
            adding: false,
            selected: None,
            secret,
            claude_code,
            interval,
            threshold,
            message: None,
            login_status: None,
            kimi_code: None,
            autostart_on: crate::autostart::is_enabled(),
        }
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
        let old_lang = self.lang.clone();
        match settings_update(&self.state, patch) {
            Ok(updated) => {
                let lang_changed = updated.language != old_lang;
                self.lang = updated.language;
                if lang_changed {
                    crate::tray::refresh_tray();
                }
                self.message = Some(self.t("settings.configSaved"));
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

    fn start_login(&mut self, provider: ProviderId, cx: &mut Context<Self>) {
        let state = self.state.clone();
        cx.spawn(async move |this, cx| {
            let st = state.clone();
            let started = crate::tokio_runtime()
                .spawn(async move {
                    match provider {
                        ProviderId::Claude => start_claude_login(&st).map(|_| String::new()),
                        ProviderId::Codex => start_codex_login(&st).await.map(|_| String::new()),
                        ProviderId::Antigravity => {
                            start_antigravity_login(&st).await.map(|_| String::new())
                        }
                        ProviderId::Kimi => start_kimi_login(&st).await.map(|info| info.user_code),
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
            loop {
                let status = auth_login_status(&state, provider.vault_id().to_string())
                    .unwrap_or_else(|_| "none".to_string());
                let settled =
                    status == "complete" || status.starts_with("failed") || status == "none";
                let _ = this.update(cx, |view, cx| {
                    view.login_status = Some(status.clone());
                    if kimi_code.is_some() {
                        view.kimi_code = kimi_code.clone();
                    }
                    if status == "complete" {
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
        let code = self.claude_code.read(cx).text.trim().to_string();
        if code.is_empty() {
            return;
        }
        let state = self.state.clone();
        cx.spawn(async move |this, cx| {
            let result = crate::tokio_runtime()
                .spawn(async move { complete_claude_login(&state, code).await })
                .await;
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(Ok(())) => {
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

    fn save_secret(&mut self, provider: ProviderId, cx: &mut Context<Self>) {
        let secret = self.secret.read(cx).text.trim().to_string();
        if secret.is_empty() {
            self.message = Some(self.t("settings.saveFailed"));
            cx.notify();
            return;
        }
        match self.state.store.set(provider, "default", &secret) {
            Ok(()) => {
                self.message = Some(self.locales.t_repl(
                    &self.lang,
                    "settings.saved",
                    &[("provider", provider.display_name())],
                ));
                self.secret
                    .update(cx, |field, cx| field.set_text(String::new(), cx));
                self.adding = false;
                self.selected = None;
                self.refresh(cx);
            }
            Err(_) => self.message = Some(self.t("settings.saveFailed")),
        }
        cx.notify();
    }

    fn remove_provider(&mut self, provider: ProviderId, cx: &mut Context<Self>) {
        let _ = self.state.store.delete(provider, "default");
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
        let needle = self.search.read(cx).text.trim().to_lowercase();
        let mut col = div()
            .w(px(190.0))
            .h_full()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .bg({
                let mut c = rgb(t.surface);
                if theme_info.scene.is_some() {
                    c.a = 0.85;
                }
                c
            })
            .border_r_1()
            .border_color(rgb(SURFACE_EDGE))
            .child(div().child(self.search.clone()))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(t.text_dim))
                    .pt_2()
                    .child(self.t("settings.categories")),
            );
        for (section, key) in [
            (Section::Providers, "settings.tabAccounts"),
            (Section::Appearance, "settings.tabAppearance"),
            (Section::General, "settings.tabGeneral"),
        ] {
            let label = self.t(key);
            let glyph = match section {
                Section::Providers => "◉",
                Section::Appearance => "✦",
                Section::General => "⚙",
            };
            if !needle.is_empty() && !label.to_lowercase().contains(&needle) {
                continue;
            }
            let active = self.section == section;
            col = col.child(
                div()
                    .id(SharedString::from(format!("nav-{key}")))
                    .w_full()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(rgb(if active { ACCENT } else { SURFACE }))
                    .hover(|s| s.bg(rgb(0x161d2e)))
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        this.section = section;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(if active { t.bg } else { t.text }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(if active { t.bg } else { t.text_dim }))
                                            .child(glyph),
                                    )
                                    .child(label),
                            ),
                    ),
            );
        }
        col
    }
}

impl Render for SettingsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme_info = crate::themes::theme(&current_settings(&self.state).theme);
        let t = theme_info.tokens;
        let title_key = match self.section {
            Section::Providers => "settings.tabAccounts",
            Section::Appearance => "settings.tabAppearance",
            Section::General => "settings.tabGeneral",
        };
        let mut content = div()
            .id(SharedString::from("settings-content"))
            .overflow_y_scroll()
            .flex_1()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg({
                let mut c = rgb(t.surface);
                if theme_info.scene.is_some() {
                    c.a = 0.72;
                }
                c
            })
            .child(div().text_lg().child(self.t(title_key)));
        content = content.child(match self.section {
            Section::Providers => self.providers_pane(cx),
            Section::Appearance => self.appearance_pane(cx),
            Section::General => self.general_pane(cx),
        });
        if let Some(message) = &self.message {
            content = content.child(
                div()
                    .text_sm()
                    .text_color(rgb(ACCENT))
                    .child(message.clone()),
            );
        }
        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .relative()
            .bg(if theme_info.scene.is_some() {
                gpui::transparent_black()
            } else {
                rgb(t.bg).into()
            })
            .text_color(rgb(t.text))
            .font_family(SharedString::from(crate::themes::resolve_font_family(
                &current_settings(&self.state).font,
                false,
            )));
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
        let body = div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(self.sidebar(cx))
            .child(content);
        root.child(
            div()
                .h(px(36.0))
                .flex()
                .items_center()
                .justify_between()
                .px_3()
                .border_b_1()
                .border_color(rgb(t.surface_edge))
                .child(
                    div()
                        .window_control_area(WindowControlArea::Drag)
                        .text_sm()
                        .child(self.locales.t(&self.lang, "app.title")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .id(SharedString::from("settings-min"))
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
                                .child("–"),
                        )
                        .child(
                            div()
                                .id(SharedString::from("settings-max"))
                                .w(px(28.0))
                                .h(px(24.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_md()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(t.surface_edge)))
                                .on_click(cx.listener(|_, _e, window, _cx| window.zoom_window()))
                                .child("▢"),
                        )
                        .child(
                            div()
                                .id(SharedString::from("settings-close"))
                                .w(px(28.0))
                                .h(px(24.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_md()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(t.critical)))
                                .on_click(cx.listener(|_, _e, window, _cx| window.remove_window()))
                                .child("✕"),
                        ),
                ),
        )
        .child(body)
    }
}

pub(crate) fn settings_entity(
    cx: &mut App,
    shell: &Arc<crate::shell::Shell>,
) -> gpui::Entity<SettingsView> {
    let view = cx.new(|cx| SettingsView::new(shell.service.clone(), cx));
    let task_state = shell.service.clone();
    let anim_state = shell.service.clone();
    view.update(cx, |_, cx| {
        SettingsView::spawn_refresh(task_state, cx);
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(33))
                .await;
            let _ = this.update(cx, |_view, cx| {
                if crate::themes::theme(&current_settings(&anim_state).theme)
                    .scene
                    .is_some()
                {
                    cx.notify();
                }
            });
        })
        .detach();
    });
    view
}
