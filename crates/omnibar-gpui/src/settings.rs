//! GPUI Settings window (S6/T9): sidebar sections Proveedores /
//! Apariencia / General over the shared `omnibar-service`.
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
use gpui::{
    div, px, rgb, AppContext, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, Stateful, StatefulInteractiveElement, Styled, Window,
};
use omnibar_core::{configured_panel_snapshots, ProviderId, ProviderSnapshot, SecretStore};
use omnibar_service::{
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
const CORE_THEMES: [(&str, &str, u32, u32, u32, u32); 7] = [
    ("clay", "Clay", 0x262624, 0x33322f, 0xece9e1, 0xd4825f),
    (
        "clay-light",
        "Clay Light",
        0xf6f3ec,
        0xfffef9,
        0x2b2a27,
        0xa95334,
    ),
    ("gentle", "Gentle", 0x06080f, 0x0d0f14, 0xf3f6f9, 0x7fb4ca),
    (
        "gentleman-cute",
        "Gentleman Cute",
        0x060407,
        0x100a0f,
        0xf6eff3,
        0xf095c8,
    ),
    (
        "gentleman-sexy",
        "Gentleman Sexy",
        0x060407,
        0x100a0f,
        0xf6eff3,
        0xf43888,
    ),
    ("studio", "Studio", 0x1b1b1d, 0x232327, 0xececec, 0x7c9cbf),
    (
        "studio-light",
        "Studio Light",
        0xf7f6f3,
        0xffffff,
        0x1f1f1f,
        0x3f6a9a,
    ),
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

fn btn(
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
        let t = crate::themes::theme_tokens(&current_settings(&self.state).theme);
        let needle = self.search.read(cx).text.trim().to_lowercase();
        let mut col = div()
            .w(px(190.0))
            .h_full()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .bg(rgb(t.surface))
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
                            .child(label),
                    ),
            );
        }
        col
    }

    fn providers_pane(&self, cx: &mut Context<Self>) -> Div {
        let mut pane = div().flex().flex_col().gap_3();
        let configured = configured_panel_snapshots(&self.snapshots);
        if configured.is_empty() {
            pane = pane.child(
                div()
                    .text_sm()
                    .text_color(rgb(TEXT_DIM))
                    .child(self.t("settings.providersEmpty")),
            );
        }
        for snap in &configured {
            let provider = snap.provider;
            pane = pane.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .p_3()
                    .bg(rgb(SURFACE))
                    .border_1()
                    .border_color(rgb(SURFACE_EDGE))
                    .rounded_md()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(crate::provider_icon(provider))
                                    .child(
                                        div()
                                            .text_base()
                                            .child(provider.display_name().to_string()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(TEXT_DIM))
                                    .child(self.detail_text(snap)),
                            ),
                    )
                    .child(btn(
                        cx,
                        format!("remove-{}", provider.vault_id()),
                        self.t("settings.remove"),
                        false,
                        move |this, cx| this.remove_provider(provider, cx),
                    )),
            );
        }

        pane = pane.child(btn(
            cx,
            "toggle-add".to_string(),
            self.t(if self.adding {
                "settings.hideUnconfigured"
            } else {
                "settings.addProvider"
            }),
            false,
            |this, cx| {
                this.adding = !this.adding;
                cx.notify();
            },
        ));

        if self.adding {
            let mut picker = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_sm().child(self.t("settings.selectProvider")));
            let mut row = div().flex().flex_wrap().gap_2();
            for provider in ProviderId::all_ordered() {
                let active = self.selected == Some(provider);
                row = row.child(btn(
                    cx,
                    format!("pick-{}", provider.vault_id()),
                    provider.display_name().to_string(),
                    active,
                    move |this, cx| {
                        this.selected = Some(provider);
                        cx.notify();
                    },
                ));
            }
            picker = picker.child(row);
            pane = pane.child(picker);
        }

        if let Some(provider) = self.selected {
            let method_key = format!("settings.method{}", provider.display_name());
            let mut form = div()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .bg(rgb(SURFACE))
                .border_1()
                .border_color(rgb(SURFACE_EDGE))
                .rounded_md()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(crate::provider_icon(provider))
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(TEXT_DIM))
                                .child(self.t(&method_key)),
                        ),
                )
                .child(div().flex().gap_2().child(self.secret.clone()).child(btn(
                    cx,
                    "save-secret".to_string(),
                    self.t("settings.save"),
                    true,
                    move |this, cx| this.save_secret(provider, cx),
                )))
                .child(div().flex().gap_2().child(btn(
                    cx,
                    "provider-login".to_string(),
                    self.t("auth.login"),
                    false,
                    move |this, cx| this.start_login(provider, cx),
                )));
            if provider == ProviderId::Claude {
                form = form
                    .child(div().text_sm().child(self.t("auth.pasteCode")))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(self.claude_code.clone())
                            .child(btn(
                                cx,
                                "claude-complete".to_string(),
                                self.t("auth.complete"),
                                true,
                                |this, cx| this.complete_claude(cx),
                            )),
                    );
            }
            if provider == ProviderId::Kimi {
                if let Some(code) = &self.kimi_code {
                    form = form
                        .child(div().text_sm().child(self.t("auth.kimiInstruction")))
                        .child(div().text_lg().child(code.clone()));
                }
            }
            match self.login_status.as_deref() {
                Some("pending") => {
                    form = form.child(
                        div()
                            .flex()
                            .gap_2()
                            .child(div().text_sm().child(self.t("auth.waiting")))
                            .child(btn(
                                cx,
                                "login-cancel".to_string(),
                                self.t("auth.cancel"),
                                false,
                                move |this, cx| {
                                    let _ =
                                        cancel_login(&this.state, provider.vault_id().to_string());
                                    this.login_status = None;
                                    cx.notify();
                                },
                            )),
                    );
                }
                Some(status) if status.starts_with("failed") => {
                    form = form.child(div().text_sm().child(self.t("auth.failed")));
                }
                _ => {}
            }
            pane = pane.child(form);
        }
        pane
    }

    fn preview_card(
        &self,
        cx: &mut Context<Self>,
        id: &'static str,
        label: String,
        active: bool,
    ) -> Stateful<Div> {
        let t = crate::themes::theme_tokens(id);
        div()
            .id(SharedString::from(format!("theme-{id}")))
            .w(px(150.0))
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .bg(rgb(t.surface))
            .border_1()
            .border_color(rgb(if active { t.accent } else { SURFACE_EDGE }))
            .rounded_md()
            .cursor_pointer()
            .hover(move |s| s.border_color(rgb(t.accent)))
            .on_click(cx.listener(move |this, _e, _w, cx| {
                this.apply(
                    SettingsPatch {
                        theme: Some(id.to_string()),
                        ..Default::default()
                    },
                    cx,
                )
            }))
            .child(div().text_sm().text_color(rgb(t.text)).child(label))
            .child(
                div()
                    .h(px(6.0))
                    .w(px(80.0))
                    .rounded_full()
                    .bg(rgb(t.accent)),
            )
            .child(
                div()
                    .h(px(6.0))
                    .w(px(80.0))
                    .rounded_full()
                    .bg(rgb(t.bar_track)),
            )
    }

    fn appearance_pane(&self, cx: &mut Context<Self>) -> Div {
        let settings = current_settings(&self.state);
        let mut pane = div().flex().flex_col().gap_3();
        pane = pane.child(div().text_base().child(self.t("settings.themeCatCore")));
        let mut grid = div().flex().flex_wrap().gap_2();
        for (id, label, bg, surface, text, accent) in CORE_THEMES {
            let active = settings.theme == id;
            grid = grid.child(
                div()
                    .id(SharedString::from(format!("theme-{id}")))
                    .w(px(150.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .bg(rgb(surface))
                    .border_1()
                    .border_color(rgb(if active { accent } else { SURFACE_EDGE }))
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgb(accent)))
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        this.apply(
                            SettingsPatch {
                                theme: Some(id.to_string()),
                                ..Default::default()
                            },
                            cx,
                        )
                    }))
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(text))
                            .child(label.to_string()),
                    )
                    .child(div().h(px(6.0)).w(px(80.0)).rounded_full().bg(rgb(accent))),
            );
            let _ = bg;
        }
        pane = pane.child(grid);

        for (heading_key, ids) in [
            ("settings.themeCatAnimated", ANIMATED_THEMES),
            ("settings.themeCatPopular", POPULAR_THEMES),
        ] {
            pane = pane.child(div().text_base().child(self.t(heading_key)));
            let mut row = div().flex().flex_wrap().gap_2();
            for id in ids {
                let label = {
                    let raw = id.replace('-', " ");
                    let mut chars = raw.chars();
                    match chars.next() {
                        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                        None => raw,
                    }
                };
                row = row.child(self.preview_card(cx, id, label, settings.theme == *id));
            }
            pane = pane.child(row);
        }

        pane = pane
            .child(div().text_base().child(self.t("settings.font")))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(TEXT_DIM))
                    .child(settings.font.clone()),
            )
            .child(self.font_list(cx, true, &settings.font))
            .child(div().text_base().child(self.t("settings.monoFont")))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(TEXT_DIM))
                    .child(settings.mono_font.clone()),
            )
            .child(self.font_list(cx, false, &settings.mono_font));
        pane
    }

    fn font_list(&self, cx: &mut Context<Self>, is_ui: bool, current: &str) -> Stateful<Div> {
        let mut list = div()
            .id(SharedString::from(if is_ui {
                "ui-font-list"
            } else {
                "mono-font-list"
            }))
            .overflow_y_scroll()
            .h(px(132.0))
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(rgb(SURFACE_EDGE))
            .rounded_md();
        for (i, family) in self.fonts.iter().enumerate() {
            let family = family.clone();
            let family_label = family.clone();
            let active = family == current;
            list = list.child(
                div()
                    .id(SharedString::from(format!(
                        "{}-font-{i}",
                        if is_ui { "ui" } else { "mono" }
                    )))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0x161d2e)))
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        let patch = if is_ui {
                            SettingsPatch {
                                font: Some(family.clone()),
                                ..Default::default()
                            }
                        } else {
                            SettingsPatch {
                                mono_font: Some(family.clone()),
                                ..Default::default()
                            }
                        };
                        this.apply(patch, cx)
                    }))
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(if active { ACCENT } else { TEXT }))
                            .child(family_label),
                    ),
            );
        }
        list
    }

    fn general_pane(&self, cx: &mut Context<Self>) -> Div {
        let settings = current_settings(&self.state);
        let mut pane = div().flex().flex_col().gap_3();
        pane = pane
            .child(div().text_base().child(self.t("app.language")))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(btn(
                        cx,
                        "lang-en".to_string(),
                        "English".to_string(),
                        self.lang == "en",
                        |this, cx| {
                            this.apply(
                                SettingsPatch {
                                    language: Some("en".to_string()),
                                    ..Default::default()
                                },
                                cx,
                            )
                        },
                    ))
                    .child(btn(
                        cx,
                        "lang-es".to_string(),
                        "Español".to_string(),
                        self.lang == "es",
                        |this, cx| {
                            this.apply(
                                SettingsPatch {
                                    language: Some("es".to_string()),
                                    ..Default::default()
                                },
                                cx,
                            )
                        },
                    )),
            )
            .child(div().text_base().child(self.t("settings.refreshInterval")))
            .child(div().flex().gap_2().child(self.interval.clone()).child(btn(
                cx,
                "apply-interval".to_string(),
                self.t("settings.apply"),
                true,
                |this, cx| {
                    let parsed = this.interval.read(cx).text.trim().parse::<u64>().ok();
                    match parsed {
                        Some(minutes) => this.apply(
                            SettingsPatch {
                                refresh_interval_minutes: Some(minutes),
                                ..Default::default()
                            },
                            cx,
                        ),
                        None => {
                            this.message = Some(this.t("settings.configFailed"));
                            cx.notify();
                        }
                    }
                },
            )))
            .child(div().text_base().child(self.t("settings.alertThreshold")))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(self.threshold.clone())
                    .child(btn(
                        cx,
                        "apply-threshold".to_string(),
                        self.t("settings.apply"),
                        true,
                        |this, cx| {
                            let parsed = this.threshold.read(cx).text.trim().parse::<f64>().ok();
                            match parsed {
                                Some(percent) => this.apply(
                                    SettingsPatch {
                                        alert_threshold_percent: Some(percent),
                                        ..Default::default()
                                    },
                                    cx,
                                ),
                                None => {
                                    this.message = Some(this.t("settings.configFailed"));
                                    cx.notify();
                                }
                            }
                        },
                    )),
            )
            .child(div().text_base().child(self.t("settings.surfaces")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(self.t("settings.widgetOnStartup")))
                    .child(btn(
                        cx,
                        "toggle-widget-startup".to_string(),
                        self.t(if settings.widget_on_startup {
                            "settings.autostartOn"
                        } else {
                            "settings.autostartOff"
                        }),
                        settings.widget_on_startup,
                        move |this, cx| {
                            let current = current_settings(&this.state).widget_on_startup;
                            this.apply(
                                SettingsPatch {
                                    widget_on_startup: Some(!current),
                                    ..Default::default()
                                },
                                cx,
                            )
                        },
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(self.t("settings.panelOnStartup")))
                    .child(btn(
                        cx,
                        "toggle-panel-startup".to_string(),
                        self.t(if settings.panel_on_startup {
                            "settings.autostartOn"
                        } else {
                            "settings.autostartOff"
                        }),
                        settings.panel_on_startup,
                        move |this, cx| {
                            let current = current_settings(&this.state).panel_on_startup;
                            this.apply(
                                SettingsPatch {
                                    panel_on_startup: Some(!current),
                                    ..Default::default()
                                },
                                cx,
                            )
                        },
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(self.t("settings.autostart")))
                    .child(btn(
                        cx,
                        "toggle-autostart".to_string(),
                        self.t(if self.autostart_on {
                            "settings.autostartOn"
                        } else {
                            "settings.autostartOff"
                        }),
                        self.autostart_on,
                        move |this, cx| {
                            match crate::autostart::set_enabled(!this.autostart_on) {
                                Ok(()) => {
                                    this.autostart_on = !this.autostart_on;
                                    this.message = Some(this.t("settings.configSaved"));
                                    crate::tray::refresh_tray();
                                }
                                Err(_) => this.message = Some(this.t("settings.configFailed")),
                            }
                            cx.notify()
                        },
                    )),
            );
        pane
    }
}

impl Render for SettingsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = crate::themes::theme_tokens(&current_settings(&self.state).theme);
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
        div()
            .size_full()
            .flex()
            .bg(rgb(t.bg))
            .text_color(rgb(t.text))
            .child(self.sidebar(cx))
            .child(content)
    }
}
